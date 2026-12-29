//! The log file tests. Every file is under a temp folder.

use super::{KEEP, file_name, is_run_log, prune};

/// A fresh temp folder for one test.
fn temp(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-log-file-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// The name is the UTC time and the pid, and the shape
/// test accepts it; a leap day lands on its date.
///
/// Fixture: two instants checked against an independent clock (Python's
/// `datetime`): `1762250000` = 2025-11-04 09:53:20, `951782400`
/// = 2000-02-29 00:00:00.
/// Fails when `civil_from_days` drops its March-based month shift (`month =
/// mp + 1`).
#[test]
fn the_name_is_the_utc_time_and_the_pid() {
    assert_eq!(
        file_name(1_762_250_000, 4242),
        "eden-20251104-095320-4242.log"
    );
    assert_eq!(file_name(951_782_400, 7), "eden-20000229-000000-7.log");
    assert!(is_run_log(&file_name(1_762_250_000, 4242)));
}

/// Pruning keeps the newest `keep` run logs and never touches another file,
/// `eden-exit.log` (same prefix and suffix) included.
///
/// Fixture: `KEEP + 5` run logs of increasing time, plus `eden-exit.log`,
/// `running.txt` and `eden-2026-notes.log` (a near miss of the shape).
/// Fails when `is_run_log` checks only the prefix and suffix (`eden-exit.log`
/// and the near miss are deleted), or when the newest are deleted instead of
/// the oldest.
#[test]
fn rotation_keeps_the_newest_and_only_run_logs() {
    let dir = temp("prune");
    let count = KEEP + 5;
    let names: Vec<String> = (0..count)
        .map(|i| file_name(1_762_250_000 + u64::try_from(i).expect("small") * 60, 1))
        .collect();
    for name in &names {
        std::fs::write(dir.join(name), "x").expect("write");
    }
    for other in ["eden-exit.log", "running.txt", "eden-2026-notes.log"] {
        std::fs::write(dir.join(other), "keep").expect("write");
    }
    prune(&dir, KEEP);
    for (i, name) in names.iter().enumerate() {
        assert_eq!(dir.join(name).exists(), i >= 5, "{name}");
    }
    for other in ["eden-exit.log", "running.txt", "eden-2026-notes.log"] {
        assert!(dir.join(other).exists(), "{other}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
