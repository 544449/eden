//! The Objective Timer's finished runs on disk, GWToolbox's
//! `SaveRuns` / `LoadRuns` (`ObjectiveTimerWindow.cpp` 1286–1385,
//! `e5189c58c`) over `eden_client::timers::objectives::record`.
//!
//! - **Where**: `[paths] objective_runs` (the launcher's
//!   "Objective runs folder", inside the
//!   Eden folder when portable), else `ObjectiveRuns/` in Eden's local data. A
//!   test build touches no player file. GWToolbox's own runs are not read.
//! - **Save**: a stopped run is written into its UTC day's file
//!   (`record::file_name`), merged with what the file holds (`record::merge`).
//!   A day file that does not read or decode is kept as it is and the run is
//!   not saved (reported).
//! - **Load**: once, the newest day files until `record::MAX_RUNS` runs
//!   (GWToolbox's `max_objectives_in_memory`), as stopped past runs.
//!
//! Eden-original glue; the record is `eden_client`'s.

use std::path::Path;

use eden_client::timers::objectives::record::{self, RunRecord};

use eden_base::saved_file::Saved;

use eden_base::saved_file::load;

use eden_base::saved_file::name_held;

use eden_base::account_store::read;
use eden_base::saved_file::write;

/// The directory's name in Eden's local data directory.
pub(crate) const DIR: &str = eden_client::setup::machine::OBJECTIVE_RUNS_DIR;

/// The runs folder (`[paths] objective_runs`, else [`DIR`]); in a test
/// build only the test's own directory, if it set one.
fn runs_dir() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        eden_base::account_store::test_root()
    } else {
        eden_base::profile::setting_dir(eden_client::setup::settings::PathKey::ObjectiveRuns, DIR)
    }
}
/// The most bytes read of one day's file.
const MAX_FILE_BYTES: u64 = 4 << 20;
/// A day file's name prefix (`record::file_name`).
const PREFIX: &str = "ObjectiveTimerRuns_";

/// The runs read from disk.
#[derive(Debug, Default)]
pub(super) struct RunsStore {
    loaded: bool,
    /// The past runs, oldest first.
    pub(super) past: Vec<RunRecord>,
}

/// `dir`'s day files, newest first.
fn day_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<std::path::PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with(PREFIX)
                    && Path::new(n)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
            })
        })
        .collect();
    files.sort();
    files.reverse();
    files
}

impl RunsStore {
    /// `LoadRuns`, once: the newest day files until `record::MAX_RUNS`.
    pub(super) fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(dir) = runs_dir() else {
            return;
        };
        for path in day_files(&dir) {
            if self.past.len() >= record::MAX_RUNS {
                break;
            }
            let Some(text) = read(&path, MAX_FILE_BYTES) else {
                continue;
            };
            match record::decode(&text) {
                Some(runs) => {
                    let room = record::MAX_RUNS.saturating_sub(self.past.len());
                    self.past.extend(runs.into_iter().rev().take(room));
                }
                None => eden_base::report(&format_args!(
                    "{}: not a runs file; skipped",
                    path.display()
                )),
            }
        }
        self.past.sort_by_key(|r| r.utc_start);
    }

    /// `SaveRuns` for one stopped run: merged into its day's file.
    pub(super) fn save(run: RunRecord) {
        let Some(dir) = runs_dir() else {
            return;
        };
        let path = dir.join(record::file_name(run.utc_start));
        let decode = |t: &str| record::decode(t).ok_or("not a runs file");
        let runs = match load(&path, MAX_FILE_BYTES, decode) {
            Saved::Absent => Vec::new(),
            Saved::Loaded(runs) => runs,
            // The day's other runs are in it: kept as it is, this run not saved.
            Saved::Unreadable(e) => {
                eden_base::report(&format_args!(
                    "{}: {e}; kept as it is, this run not saved",
                    path.display()
                ));
                name_held(&path);
                return;
            }
        };
        write(&path, &record::encode(&record::merge(runs, run)));
    }
}

#[cfg(test)]
mod tests {
    use super::{RunRecord, RunsStore, record};
    use eden_base::account_store::TEST_ROOT;

    use eden_base::account_store::set_test_root;

    /// A day file this build cannot read is not saved over by the next
    /// stopped run; with no file, the run creates one. Catches an unreadable
    /// day file replaced by the new run alone.
    #[test]
    fn an_unreadable_day_file_is_kept_and_an_absent_one_is_created() {
        let dir = set_test_root("runs-held");
        let run = RunRecord {
            utc_start: 1_700_000_000,
            mission: 7,
            duration: Some(1000),
            failed: false,
            objectives: Vec::new(),
        };
        let path = dir.join(record::file_name(run.utc_start));
        let bytes = b"not a runs file";
        std::fs::write(&path, bytes).expect("write");
        RunsStore::save(run.clone());
        assert_eq!(std::fs::read(&path).expect("read"), bytes);

        std::fs::remove_file(&path).expect("remove");
        RunsStore::save(run);
        let text = std::fs::read_to_string(&path).expect("created");
        assert_eq!(record::decode(&text).expect("decodes").len(), 1);
        TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
