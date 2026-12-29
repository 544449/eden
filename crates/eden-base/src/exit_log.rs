//! A trace of every way Eden ends, in a file.
//!
//! A GPU reset under alt-tab (`LiveKernelEvent 117`) can take
//! the window down leaving nothing behind. This module appends one line per
//! ending to `eden-exit.log` in the profile's logs folder
//! (`<profile>/logs/eden-exit.log`): a panic (its message, redacted, its place and backtrace;
//! eden-cli's `launcher::crash` hook), a lost device or surface, and `main`'s
//! return. The file is capped: past [`MAX_BYTES`] it starts again. It is
//! the one ending record: the problem screen shows its last record ([`last_record`]), and
//! the run marker decides whether that ending was orderly.
//!
//! Eden-original.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The file's name in the profile's logs folder.
const FILE_NAME: &str = "eden-exit.log";
/// Past this size the next line starts the file again.
const MAX_BYTES: u64 = 1 << 20;
/// Every record's first line starts with this (`record_to`'s stamp).
const RECORD_START: &str = "unix ";

/// The file, resolved once (after `main` installed the profile).
pub fn path() -> Option<&'static PathBuf> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| crate::profile::logs_dir().map(|dir| dir.join(FILE_NAME)))
        .as_ref()
}

/// Appends `line`, stamped with the wall clock (UTC) and the seconds since
/// start; a write that fails is lost (there is nowhere else to say so).
pub fn record(line: &std::fmt::Arguments<'_>) {
    if let Ok(mut last) = LAST.lock() {
        *last = Some(line.to_string());
    }
    RECORDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some(path) = path() {
        record_to(path, line);
    }
}

/// How many endings this process recorded.
static RECORDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The last one, as recorded (unstamped).
static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A mark of the endings recorded so far ([`recorded_since`]).
pub fn mark() -> u64 {
    RECORDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The last ending recorded after `mark`, when one was (a
/// session that ended with a line here re-opens the problem screen with it).
pub fn recorded_since(mark: u64) -> Option<String> {
    if self::mark() <= mark {
        return None;
    }
    LAST.lock().ok().and_then(|last| last.clone())
}

/// [`record`] into `path`; its folder is made when missing.
fn record_to(path: &std::path::Path, line: &std::fmt::Arguments<'_>) {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _lost = std::fs::create_dir_all(parent);
    }
    let fresh = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(!fresh)
        .write(true)
        .truncate(fresh)
        .open(path);
    if let Ok(mut file) = file {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _lost = writeln!(
            file,
            "{RECORD_START}{since} {} pid {}: {line}",
            crate::Stamp,
            std::process::id()
        );
    }
}

/// The last record's first line in an exit log's text (the problem screen's "how Eden
/// ended last time"): a panic's backtrace lines are not records, and neither are
/// `own_pid`'s (this run's start is written before the last run is read).
pub fn last_record(text: &str, own_pid: u32) -> Option<&str> {
    let own = format!(" pid {own_pid}: ");
    text.lines()
        .rev()
        .find(|l| l.starts_with(RECORD_START) && !l.contains(&own))
}

/// Records the start. Call in `main` once the profile is installed; the
/// panic hook is eden-cli's `launcher::crash::install_hook`'s.
pub fn install() {
    record(&format_args!("start, {}", crate::version::eden_version()));
}

#[cfg(test)]
mod tests {
    use super::{MAX_BYTES, last_record, record_to};

    /// Lines append, stamped, and a file past the cap starts again.
    /// Opened without `append`, the first line is gone.
    #[test]
    fn lines_append_and_the_file_is_capped() {
        let dir = std::env::temp_dir().join(format!("eden-exit-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        let path = dir.join("eden-exit.log");
        let _gone = std::fs::remove_file(&path);
        record_to(&path, &format_args!("first"));
        record_to(&path, &format_args!("the device was lost"));
        let text = std::fs::read_to_string(&path).expect("the log");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].ends_with(": first") && lines[0].starts_with("unix "));
        assert!(lines[1].ends_with(": the device was lost"));
        let big = vec![b'x'; usize::try_from(MAX_BYTES).unwrap_or(0) + 1];
        std::fs::write(&path, big).expect("a full log");
        record_to(&path, &format_args!("after the cap"));
        let text = std::fs::read_to_string(&path).expect("the log");
        assert_eq!(text.lines().count(), 1, "the capped file started again");
        let _gone = std::fs::remove_dir_all(&dir);
    }

    /// The problem screen's last ending is the last record's first line, never a backtrace
    /// line; a file with no record has none.
    ///
    /// Fixture: a start record, then a panic record whose backtrace lines
    /// follow it.
    /// Fails when `last_record` returns `text.lines().last()`, the backtrace's
    /// last frame.
    #[test]
    fn the_last_ending_is_the_last_record_not_its_backtrace() {
        let text = "unix 1 [   0.001s] pid 7: start, Eden 0.0.0 (unknown)\n\
                    unix 2 [   3.000s] pid 7: PANIC on thread 'main': boom\n   \
                    0: std::backtrace\n   1: eden_cli::main\n";
        assert_eq!(
            last_record(text, 8),
            Some("unix 2 [   3.000s] pid 7: PANIC on thread 'main': boom")
        );
        assert_eq!(last_record("   0: frame\n", 8), None);
    }

    /// The last run's ending, not this run's own start: `main` records its
    /// start before the run marker reads the log.
    /// Fails with no pid filter: this run's start line.
    #[test]
    fn the_last_record_is_the_last_runs_not_this_ones() {
        let text = "unix 1 [   0.001s] pid 7: start, Eden 0.0.0 (unknown)\n\
                    unix 9 [   0.002s] pid 8: start, Eden 0.0.0 (unknown)\n";
        assert_eq!(
            last_record(text, 8),
            Some("unix 1 [   0.001s] pid 7: start, Eden 0.0.0 (unknown)")
        );
    }
}
