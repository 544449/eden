use super::{
    GENERATIONS_KEPT, GenerationFile, Swept, io_error_kind, parse_generation_file,
    sweep_index_generations,
};
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "eden-sweep-{label}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(name), bytes).expect("write");
    }

    /// Writes both files of a generation.
    fn generation(&self, generation: u64) {
        self.write(&format!("{generation:010}.idx"), b"snapshot");
        self.write(&format!("{generation:010}.log"), b"log");
    }

    fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.0)
            .expect("read_dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_two_names_this_crate_writes_are_recognised() {
    assert_eq!(
        parse_generation_file("0000000000.idx"),
        Some((0, GenerationFile::Snapshot))
    );
    assert_eq!(
        parse_generation_file("0000000042.log"),
        Some((42, GenerationFile::Log))
    );
    assert_eq!(
        parse_generation_file("9999999999.idx"),
        Some((9_999_999_999, GenerationFile::Snapshot))
    );
    // Past ten digits the writer's `{:010}` simply stops padding, and the
    // round trip follows it there rather than capping at a fixed width.
    assert_eq!(
        parse_generation_file("10000000000.idx"),
        Some((10_000_000_000, GenerationFile::Snapshot))
    );
}

#[test]
fn every_other_name_is_foreign() {
    // The question this answers is not "what does the sweep delete" but
    // "what could a CORRECT file look like that this deletes anyway", so
    // each case is a name a user, a backup tool or another Eden version
    // could plausibly leave in `index/`.
    for name in [
        "SUPERBLOCK",
        "LOCK",
        "notes.txt",
        "0000000042.idx.bak",
        "0000000042.bak",
        "0000000042.IDX",  // never fold case, not even to delete
        "0000000042.Log",  //
        "0000000042.idxx", //
        "0000000042.seg",
        "42.idx",                 // unpadded
        "00000000042.idx",        // over-padded
        "+000000042.idx",         // `u64::from_str` accepts the sign; the round trip does not
        "000000004 2.idx",        // embedded space
        "0000000042 .idx",        // trailing space before the extension
        "０００００００４２.idx", // full-width digits: `is_numeric` would accept these
        ".idx",
        "",
        ".log",
        "0000000042.idx.tmp",
    ] {
        assert_eq!(
            parse_generation_file(name),
            None,
            "{name} must not be recognised as an index generation file"
        );
    }
}

#[test]
fn nothing_between_the_two_slots_can_be_swept() {
    // Sharpened: enough generations between the named pair that a rank
    // window of two could not have covered them. Under a `max` floor, 7 and
    // 8 would both go.
    let dir = Dir::new("two-slot");
    for generation in [3, 7, 8, 9, 10, 14] {
        dir.generation(generation);
    }

    let swept = sweep_index_generations(dir.path(), &[14, 3]);

    assert_eq!(
        swept,
        Swept::default(),
        "the floor is 3; nothing is below it"
    );
    assert_eq!(dir.names().len(), 12);
}

#[test]
fn below_the_lower_slot_the_rank_window_still_applies() {
    let dir = Dir::new("two-slot-below");
    for generation in [1, 2, 5, 9, 20, 21] {
        dir.generation(generation);
    }

    // Floor is 20. Below it: 1, 2, 5, 9 -- keep the two largest (9, 5).
    let swept = sweep_index_generations(dir.path(), &[21, 20]);

    assert!(dir.path().join("0000000009.idx").exists(), "rank 1");
    assert!(dir.path().join("0000000005.idx").exists(), "rank 2");
    assert!(!dir.path().join("0000000002.idx").exists());
    assert!(!dir.path().join("0000000001.idx").exists());
    assert_eq!(swept.generations, 2);
    assert_eq!(swept.files, 4);
}

#[test]
fn selection_is_by_rank_because_generations_are_not_consecutive() {
    // `named - GENERATIONS_KEPT` arithmetic would compute 998 and 997 here
    // and keep NOTHING, sweeping two generations a reader may hold. Stems
    // are `superblock.generation` at each checkpoint, and ordinary commits
    // advance that number without writing a stem.
    let dir = Dir::new("rank");
    for generation in [4, 61, 340, 1000] {
        dir.generation(generation);
    }

    let swept = sweep_index_generations(dir.path(), &[1000]);

    assert!(dir.path().join("0000001000.idx").exists(), "named");
    assert!(dir.path().join("0000000340.idx").exists(), "rank 1");
    assert!(dir.path().join("0000000061.idx").exists(), "rank 2");
    assert!(!dir.path().join("0000000004.idx").exists(), "rank 3 goes");
    assert_eq!(swept.generations, 1);
    assert_eq!(swept.files, 2);
    assert_eq!(GENERATIONS_KEPT, 2, "the numbers above are stated for K=2");
}

#[test]
fn a_generations_two_files_go_together() {
    let dir = Dir::new("pair");
    for generation in [1, 2, 3, 4] {
        dir.generation(generation);
    }

    sweep_index_generations(dir.path(), &[4]);

    // `read_published` reads both, so a swept `.log` beside a kept `.idx`
    // would be the same race with a subtler symptom.
    assert_eq!(
        dir.names(),
        vec![
            "0000000002.idx".to_owned(),
            "0000000002.log".to_owned(),
            "0000000003.idx".to_owned(),
            "0000000003.log".to_owned(),
            "0000000004.idx".to_owned(),
            "0000000004.log".to_owned(),
        ]
    );
}

#[test]
fn nothing_at_or_above_the_named_line_is_touched() {
    let dir = Dir::new("above");
    dir.generation(5);
    // A checkpoint that wrote its files and died before the superblock.
    dir.generation(6);

    let swept = sweep_index_generations(dir.path(), &[5]);

    assert_eq!(swept, Swept::default(), "nothing is below the line");
    assert_eq!(dir.names().len(), 4);
}

#[test]
fn a_foreign_file_survives_a_sweep_that_removes_everything_it_owns() {
    let dir = Dir::new("foreign");
    for generation in [1, 2, 3, 4] {
        dir.generation(generation);
    }
    dir.write("0000000001.IDX-notes", b"a human left this here");
    dir.write("README", b"and this");

    let swept = sweep_index_generations(dir.path(), &[4]);

    assert_eq!(swept.generations, 1);
    assert_eq!(swept.files, 2);
    assert_eq!(swept.failed, 0);
    assert!(dir.path().join("0000000001.IDX-notes").exists());
    assert!(dir.path().join("README").exists());
}

#[test]
fn a_directory_wearing_a_generation_name_is_not_removed() {
    let dir = Dir::new("dir-name");
    std::fs::create_dir(dir.path().join("0000000001.idx")).expect("create dir");
    for generation in [2, 3, 4] {
        dir.generation(generation);
    }

    let swept = sweep_index_generations(dir.path(), &[4]);

    assert_eq!(swept.files, 0);
    assert!(dir.path().join("0000000001.idx").is_dir());
}

#[test]
fn an_absent_index_directory_is_not_a_failure() {
    let dir = Dir::new("absent");
    let missing = dir.path().join("nope");
    assert_eq!(
        sweep_index_generations(&missing, &[7]),
        Swept::default(),
        "a sweep never fails; the open that follows reports the real fault"
    );
}

#[test]
fn an_empty_named_set_removes_nothing() {
    // Unreachable through `ContainerWriter`, and the safe direction anyway:
    // a sweep with no idea what is live must remove nothing rather than
    // treat "no floor" as "everything is below the floor".
    let dir = Dir::new("unnamed");
    for generation in [1, 2, 3, 4, 5] {
        dir.generation(generation);
    }

    assert_eq!(sweep_index_generations(dir.path(), &[]), Swept::default());
    assert_eq!(dir.names().len(), 10);
}

#[test]
fn bytes_are_counted_for_removed_files_only() {
    let dir = Dir::new("bytes");
    dir.write("0000000001.idx", &[0u8; 100]);
    dir.write("0000000001.log", &[0u8; 23]);
    for generation in [2, 3, 4] {
        dir.generation(generation);
    }

    let swept = sweep_index_generations(dir.path(), &[4]);

    assert_eq!(swept.bytes, 123);
    assert_eq!(swept.files, 2);
}

#[test]
fn two_sweeps_reports_add() {
    let mut total = Swept::default();
    total.absorb(Swept {
        generations: 1,
        files: 2,
        bytes: 30,
        failed: 0,
    });
    total.absorb(Swept {
        generations: 2,
        files: 4,
        bytes: 12,
        failed: 1,
    });
    assert_eq!(
        total,
        Swept {
            generations: 3,
            files: 6,
            bytes: 42,
            failed: 1,
        }
    );
}

#[test]
fn the_error_classifier_is_total() {
    use std::io::{Error, ErrorKind};

    // The three that matter on Windows arrive through `raw_os_error`, and
    // two of them do NOT have a named `ErrorKind` -- measured, see the
    // function's docs.
    assert_eq!(
        io_error_kind(&Error::from_raw_os_error(32)),
        "sharing_violation"
    );
    assert_eq!(
        io_error_kind(&Error::from_raw_os_error(33)),
        "lock_violation"
    );
    assert_eq!(io_error_kind(&Error::from_raw_os_error(5)), "access_denied");
    assert_eq!(
        io_error_kind(&Error::from(ErrorKind::NotFound)),
        "not_found"
    );
    assert_eq!(
        io_error_kind(&Error::from(ErrorKind::PermissionDenied)),
        "permission_denied"
    );
    // Total: an unmatched OS code renders as the number, and an error with
    // no OS code at all still renders.
    assert_eq!(io_error_kind(&Error::from_raw_os_error(1234)), "1234");
    assert_eq!(
        io_error_kind(&Error::from(ErrorKind::OutOfMemory)),
        "unclassified"
    );
}

/// A delete blocked by a sharing violation is counted and retried later.
///
/// Measured (Win 11 Pro 10.0.26200, NTFS, rustc 1.97.1): a
/// delete succeeds with an ordinary `File::open` handle held, because Rust
/// std sets `FILE_SHARE_DELETE`. It fails only when the holder omitted that
/// share flag — an antivirus or a backup agent, never Eden's own reader.
#[cfg(windows)]
#[test]
fn a_delete_blocked_by_a_sharing_violation_is_counted_and_retried_later() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x0000_0001;

    let dir = Dir::new("sharing");
    for generation in [1, 2, 3, 4] {
        dir.generation(generation);
    }

    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(dir.path().join("0000000001.idx"))
        .expect("hold the superseded snapshot open");

    let swept = sweep_index_generations(dir.path(), &[4]);
    assert_eq!(swept.failed, 1, "the held file must be reported, not lost");
    assert_eq!(swept.files, 1, "and its sibling must still go");
    assert!(dir.path().join("0000000001.idx").exists());
    assert_eq!(
        swept.generations, 0,
        "a generation that lost one of two files is not a generation removed"
    );

    // Release it: the file is still superseded, so the next sweep takes it
    // with no bookkeeping carried between the two.
    drop(held);
    let again = sweep_index_generations(dir.path(), &[4]);
    assert_eq!(again.files, 1);
    assert_eq!(again.failed, 0);
    assert!(!dir.path().join("0000000001.idx").exists());

    // THE DEFECT THIS TEST EXISTS FOR. One generation was removed, across
    // two sweeps. A counter keyed on the PLAN, or on "at least one file
    // went", reports 2 -- and `Swept` is the only thing that says what the
    // sweep did, so it would be unreliable exactly when something had gone
    // wrong.
    let mut total = swept;
    total.absorb(again);
    assert_eq!(
        total.generations, 1,
        "a retried generation must not be counted twice"
    );
    assert_eq!(total.files, 2);
}

/// Eden's own reader never blocks a sweep, which is what makes the
/// `failed` counter a report about *other* software rather than about us.
#[cfg(windows)]
#[test]
fn eden_s_own_open_handle_does_not_block_a_delete() {
    let dir = Dir::new("shared-delete");
    for generation in [1, 2, 3, 4] {
        dir.generation(generation);
    }
    let held = std::fs::File::open(dir.path().join("0000000001.idx")).expect("open");

    let swept = sweep_index_generations(dir.path(), &[4]);

    assert_eq!(swept.failed, 0, "std shares FILE_SHARE_DELETE");
    assert_eq!(swept.files, 2);
    // And the name is gone AT ONCE -- not delete-pending. This is what
    // makes a `NotFound`-keyed reader retry correct on this platform.
    assert!(!dir.path().join("0000000001.idx").exists());
    drop(held);
}

/// [`Swept::generations`] counts **removals**, never the plan.
///
/// A plan count would report a generation whose deletes all failed as swept,
/// and count it again at the sweep that finally takes it, inflating the number
/// *exactly* when something has gone wrong.
///
/// This is the control, and it is the only shape that can tell a plan count
/// from a removal count *by itself*: a generation where **every** delete
/// fails. (The sharing-violation test above holds one file of a pair; since
/// `generations` counts only generations removed in **full**, that case now
/// discriminates too, and asserts so — but it would not under an
/// "at least one file went" counter, which is why this one is here.)
#[cfg(windows)]
#[test]
fn a_generation_whose_every_delete_fails_is_not_counted_as_swept() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x0000_0001;

    let dir = Dir::new("all-fail");
    for generation in [1, 2, 3, 4] {
        dir.generation(generation);
    }
    let held: Vec<std::fs::File> = ["0000000001.idx", "0000000001.log"]
        .iter()
        .map(|name| {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(dir.path().join(name))
                .expect("hold the superseded pair open")
        })
        .collect();

    let swept = sweep_index_generations(dir.path(), &[4]);

    assert_eq!(swept.failed, 2, "both deletes must be reported");
    assert_eq!(swept.files, 0);
    assert_eq!(swept.bytes, 0);
    assert_eq!(
        swept.generations, 0,
        "nothing was removed, so nothing was swept -- a plan count says 1 here"
    );

    // And the retry does not double it: release the handles and the
    // generation is counted exactly once, by the sweep that removed it.
    drop(held);
    let again = sweep_index_generations(dir.path(), &[4]);
    assert_eq!(again.generations, 1);
    assert_eq!(again.files, 2);

    let mut total = swept;
    total.absorb(again);
    assert_eq!(total.generations, 1, "one generation, counted once");
}

/// What a blocked delete actually returns on this toolchain.
///
/// Measured on Windows 11 Pro 10.0.26200, NTFS, rustc 1.97.1: the
/// sharing-violation case reaches `ErrorKind::Uncategorized` rather than a
/// named variant. So a classifier keyed on `kind()` would fold the likeliest
/// failure here into the least informative bucket, which is why
/// [`io_error_kind`] consults `raw_os_error` **first**.
///
/// `Uncategorized` is not nameable on stable, so the reading is taken off
/// its `Debug` — the same instability that is the reason for refusing to log
/// it, used here where a changed spelling would fail the test rather than
/// silently change a field's vocabulary.
#[cfg(windows)]
#[test]
fn a_blocked_delete_is_a_sharing_violation_with_no_named_error_kind() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const ERROR_SHARING_VIOLATION: i32 = 32;

    let dir = Dir::new("blocked-kind");
    dir.generation(1);
    let path = dir.path().join("0000000001.idx");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .expect("hold it open without FILE_SHARE_DELETE");

    let error = std::fs::remove_file(&path).expect_err("the delete must be blocked");

    assert_eq!(error.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
    assert_eq!(
        format!("{:?}", error.kind()),
        "Uncategorized",
        "if std ever names this kind, `io_error_kind` can stop leading with the OS code"
    );
    assert_eq!(io_error_kind(&error), "sharing_violation");
    drop(held);
}
