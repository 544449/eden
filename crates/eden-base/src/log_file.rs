//! Every run writes its own log file:
//! `<profile>/logs/eden-<YYYYMMDD-HHMMSS>-<pid>.log`, the time in UTC.
//!
//! - **Opened before anything else logs** (`main`, right after the profile):
//!   its first line is `eden-cli`'s `version::header_line`, Eden's version and
//!   the profile.
//! - **Both streams reach it:** the `tracing` subscriber writes each event
//!   to it as well as to stdout (`main`), and `report`'s stderr lines are
//!   copied into it ([`write_line`]), so nothing that reaches a terminal is
//!   lost when there is none (a GUI-subsystem run, `eden-cli`'s `console`).
//! - **The newest [`KEEP`] are kept:** older run logs are deleted at start
//!   ([`prune`]). Only names of exactly this module's shape are touched:
//!   `eden-exit.log` and anything else in the folder are left alone.
//! - The file is written through `&File` (no lock): each event and each
//!   line is one `write_all`, appended.
//!
//! Eden-original; no reference-project provenance.

use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// How many run logs are kept, the new one included.
pub const KEEP: usize = 20;
/// The run log names' prefix and suffix.
const PREFIX: &str = "eden-";
const SUFFIX: &str = ".log";

/// This run's log file, once opened.
static LOG: OnceLock<(PathBuf, Arc<File>)> = OnceLock::new();

/// Opens this run's log file in `logs_dir` (made when missing), prunes the
/// old ones and writes `header` as its first line. `None` (reported) when
/// the file cannot be made; a second call returns the first file.
pub fn open(logs_dir: &Path, header: &str) -> Option<Arc<File>> {
    if let Some((_, file)) = LOG.get() {
        return Some(Arc::clone(file));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = logs_dir.join(file_name(now, std::process::id()));
    let opened = std::fs::create_dir_all(logs_dir).and_then(|()| {
        prune(logs_dir, KEEP.saturating_sub(1));
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
    });
    let file = match opened {
        Ok(file) => Arc::new(file),
        Err(error) => {
            crate::report(&format_args!("log file {}: {error}", path.display()));
            return None;
        }
    };
    let _lost = (&*file).write_all(format!("{header}\n").as_bytes());
    let _ = LOG.set((path, Arc::clone(&file)));
    Some(file)
}

/// This run's log file's path, once opened.
pub fn path() -> Option<&'static Path> {
    LOG.get().map(|(path, _)| path.as_path())
}

/// Appends one already-formatted line (with its newline) to this run's log
/// file, when there is one; a failed write is lost.
pub fn write_line(text: &str) {
    if let Some((_, file)) = LOG.get() {
        let _lost = (&**file).write_all(text.as_bytes());
    }
}

/// `eden-<YYYYMMDD-HHMMSS>-<pid>.log` for `unix_seconds` (UTC).
#[allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "a day, an hour and a minute of seconds: whole-number splits of a u64"
)]
pub fn file_name(unix_seconds: u64, pid: u32) -> String {
    let (year, month, day) = civil_from_days(unix_seconds / 86_400);
    let rest = unix_seconds % 86_400;
    format!(
        "{PREFIX}{year:04}{month:02}{day:02}-{:02}{:02}{:02}-{pid}{SUFFIX}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Deletes the oldest run logs in `dir` until `keep` remain (names of
/// [`file_name`]'s shape only; they sort by time). Failures are ignored: a
/// log that cannot be deleted costs disk, not the run.
pub fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_run_log)
        })
        .collect();
    logs.sort();
    let excess = logs.len().saturating_sub(keep);
    for old in logs.iter().take(excess) {
        let _ = std::fs::remove_file(old);
    }
}

/// `eden-` + 8 digits + `-` + 6 digits + `-` + digits + `.log`.
pub fn is_run_log(name: &str) -> bool {
    let Some(body) = name
        .strip_prefix(PREFIX)
        .and_then(|n| n.strip_suffix(SUFFIX))
    else {
        return false;
    };
    let mut parts = body.split('-');
    let digits = |s: Option<&str>, len: Option<usize>| {
        s.is_some_and(|s| {
            !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_digit())
                && len.is_none_or(|l| s.len() == l)
        })
    };
    digits(parts.next(), Some(8))
        && digits(parts.next(), Some(6))
        && digits(parts.next(), None)
        && parts.next().is_none()
}

/// The proleptic Gregorian date of `days` since 1970-01-01 (Howard
/// Hinnant's `civil_from_days`, unsigned for days ≥ 0).
#[allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "the published algorithm; days since 1970 are far below overflow"
)]
pub fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests;
