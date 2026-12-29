//! The cache tests. Every file is in a temp folder.
//!
//! Each test names what makes it fail.

use super::{CacheSize, clear, clear_cache_label, size, size_capped};
use crate::setup::test_dir::{TempDir, snapshot};
use std::path::Path;

fn write(path: &Path, len: usize) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("mkdir");
    }
    std::fs::write(path, vec![0xA5_u8; len]).expect("write");
}

/// A directory link: a unix symlink; on Windows a junction (`mklink /J`),
/// which needs no privilege, where `symlink_dir` needs developer mode.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("symlink");
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed: {status}");
    }
    assert!(
        std::fs::symlink_metadata(link)
            .expect("link exists")
            .file_type()
            .is_symlink(),
        "the fixture is not a link, so the test would prove nothing"
    );
}

/// A link inside the cache is neither counted nor followed by clearing:
/// the size is the cache's own file, and the folder it points at is
/// byte-identical after the clear, while the link itself is gone.
///
/// Fixture: the outside folder is 100× larger than the cache, so a walk
/// that follows the link cannot land on the same number.
///
/// Fails when `size_capped` and `clear_contents` drop the `is_symlink` arm (or
/// use `metadata` / `path.is_dir`, which follow): the size is 10 100 and
/// `outside/precious.bin` is deleted.
#[test]
fn a_link_in_the_cache_is_not_followed() {
    let root = TempDir::new("cache-link");
    let cache = root.path().join("cache");
    let outside = root.path().join("outside");
    write(&cache.join("a.bin"), 100);
    write(&outside.join("precious.bin"), 10_000);
    write(&outside.join("sub").join("also.bin"), 7);
    link_dir(&outside, &cache.join("link"));
    let before = snapshot(&outside);

    assert_eq!(
        size(&cache),
        CacheSize {
            bytes: 100,
            complete: true
        }
    );

    let cleared = clear(&cache);
    assert!(cleared.skipped.is_empty(), "{:?}", cleared.skipped);
    assert_eq!(cleared.files_removed, 1);
    assert_eq!(cleared.bytes_freed, 100);
    assert_eq!(snapshot(&outside), before, "the link's target changed");
    assert!(cache.is_dir(), "the cache folder itself is kept");
    assert_eq!(
        std::fs::read_dir(&cache).expect("read cache").count(),
        0,
        "the link itself is removed"
    );
}

/// A `cache` that is itself a link is not walked and not cleared.
///
/// Fails when `is_real_dir` / `clear` check by `Path::is_dir` (follows): the
/// size is 50 and `target/keep.bin` is deleted.
#[test]
fn a_cache_folder_that_is_a_link_is_left_alone() {
    let root = TempDir::new("cache-root-link");
    let target = root.path().join("target");
    write(&target.join("keep.bin"), 50);
    let cache = root.path().join("cache");
    link_dir(&target, &cache);
    let before = snapshot(&target);

    assert_eq!(size(&cache).bytes, 0);
    let cleared = clear(&cache);
    assert_eq!(cleared.files_removed, 0);
    assert_eq!(cleared.skipped.len(), 1, "{:?}", cleared.skipped);
    assert_eq!(snapshot(&target), before);
}

/// Past the entry cap the size is a lower bound; at the cap exactly it is
/// still complete. Fixture: five 10-byte files in nested folders.
///
/// Without the `walked >= max_entries` check `complete` is `true` under cap 3;
/// with `>` for `>=`, cap 3 walks 4.
#[test]
fn the_walk_cap_reports_at_least() {
    let root = TempDir::new("cache-cap");
    let cache = root.path().join("cache");
    write(&cache.join("1.bin"), 10);
    write(&cache.join("2.bin"), 10);
    write(&cache.join("d").join("3.bin"), 10);
    write(&cache.join("d").join("4.bin"), 10);
    write(&cache.join("d").join("e").join("5.bin"), 10);
    // Entries: 1.bin, 2.bin, d, 3.bin, 4.bin, e, 5.bin = 7.

    let full = size_capped(&cache, 7);
    assert_eq!(
        full,
        CacheSize {
            bytes: 50,
            complete: true
        }
    );

    let partial = size_capped(&cache, 3);
    assert!(!partial.complete, "{partial:?}");
    assert!(partial.bytes <= 30, "{partial:?}");
    let label = clear_cache_label(partial);
    assert!(label.starts_with("Clear cache (at least "), "{label}");
}

/// A missing cache folder is empty and complete, and clearing it does
/// nothing and reports nothing.
///
/// Fails when `clear` reports a missing folder as skipped.
#[test]
fn a_missing_cache_is_empty() {
    let root = TempDir::new("cache-missing");
    let cache = root.path().join("cache");
    assert_eq!(
        size(&cache),
        CacheSize {
            bytes: 0,
            complete: true
        }
    );
    let cleared = clear(&cache);
    assert!(cleared.skipped.is_empty(), "{:?}", cleared.skipped);
    assert!(!cache.exists(), "clearing made the folder");
}

/// The button text at each unit boundary, and "at least".
///
/// Fails when `human_bytes` rounds instead of truncating (`999 999` is `1000.0
/// KB`), or `complete` is ignored (the last row).
#[test]
fn the_size_label_at_its_boundaries() {
    let exact = |bytes| {
        clear_cache_label(CacheSize {
            bytes,
            complete: true,
        })
    };
    assert_eq!(exact(0), "Clear cache (0 B)");
    assert_eq!(exact(999), "Clear cache (999 B)");
    assert_eq!(exact(1000), "Clear cache (1.0 KB)");
    assert_eq!(exact(999_999), "Clear cache (999.9 KB)");
    assert_eq!(exact(1_000_000), "Clear cache (1.0 MB)");
    assert_eq!(exact(12_345_678), "Clear cache (12.3 MB)");
    assert_eq!(exact(999_999_999_999), "Clear cache (999.9 GB)");
    assert_eq!(exact(1_000_000_000_000), "Clear cache (1.0 TB)");
    assert_eq!(exact(u64::MAX), "Clear cache (18446744.0 TB)");
    assert_eq!(
        clear_cache_label(CacheSize {
            bytes: 12_300_000,
            complete: false
        }),
        "Clear cache (at least 12.3 MB)"
    );
}

/// Every file is cleared like any other, the map-list cache included
/// (regenerated), and nested folders go too; the
/// cache folder stays.
///
/// Fails when `clear` calls `remove_dir_all(dir)` (the folder is gone).
#[test]
fn clearing_removes_every_file_and_keeps_the_folder() {
    let root = TempDir::new("cache-clear");
    let cache = root.path().join("cache");
    write(&cache.join("maps.list"), 300);
    write(&cache.join("pipeline.bin"), 200);
    write(&cache.join("tables").join("t.bin"), 5);

    let cleared = clear(&cache);
    assert!(cleared.skipped.is_empty(), "{:?}", cleared.skipped);
    assert_eq!(cleared.files_removed, 3);
    assert_eq!(cleared.bytes_freed, 505);
    assert!(cache.is_dir());
    assert_eq!(std::fs::read_dir(&cache).expect("read").count(), 0);
    assert_eq!(
        size(&cache),
        CacheSize {
            bytes: 0,
            complete: true
        }
    );
}

/// A file in use (opened with no sharing, so Windows refuses its delete
/// with `ERROR_SHARING_VIOLATION`) is skipped and reported; the files
/// after it are still removed, and nothing panics.
///
/// Fixture: the folder holding the locked file (`sub`) sorts before
/// `z-free.bin`, so a clear that stops at the first error leaves
/// `z-free.bin`.
///
/// Fails when `clear_contents` returns at the first failed removal, all the way
/// up (`z-free.bin` remains), or `remove_file` is `.expect`ed (panic).
#[cfg(windows)]
#[test]
fn a_file_in_use_is_skipped_and_reported() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let root = TempDir::new("cache-locked");
    let cache = root.path().join("cache");
    let locked = cache.join("sub").join("a-locked.bin");
    write(&locked, 40);
    write(&cache.join("z-free.bin"), 60);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .expect("open without sharing");

    let cleared = clear(&cache);
    assert_eq!(cleared.skipped.len(), 1, "{:?}", cleared.skipped);
    assert_eq!(
        cleared.skipped.first().map(|s| s.path.as_path()),
        Some(locked.as_path())
    );
    assert!(locked.exists());
    assert!(
        !cache.join("z-free.bin").exists(),
        "the clear stopped early"
    );
    assert_eq!(cleared.files_removed, 1);
    assert_eq!(cleared.bytes_freed, 60);
    drop(held);
}

/// The unix counterpart: a file in a folder that refuses writes cannot be
/// removed (unless run as root, which the test detects and skips).
///
/// Fails on an `.expect`ed removal. A clear that stops early fails it only when
/// `read_dir` yields `a-sub` first, which unix does not promise; the Windows
/// test covers that.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_removed_is_skipped_and_reported() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = TempDir::new("cache-denied");
    let cache = root.path().join("cache");
    let sub = cache.join("a-sub");
    let stuck = sub.join("stuck.bin");
    write(&stuck, 40);
    write(&cache.join("z-free.bin"), 60);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).expect("chmod");
    let probe = sub.join("probe");
    if std::fs::write(&probe, b"x").is_ok() {
        // Root ignores the mode; the fixture cannot refuse anything.
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        return;
    }

    let cleared = clear(&cache);
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    assert_eq!(cleared.skipped.len(), 1, "{:?}", cleared.skipped);
    assert_eq!(
        cleared.skipped.first().map(|s| s.path.as_path()),
        Some(stuck.as_path())
    );
    assert!(stuck.exists());
    assert!(
        !cache.join("z-free.bin").exists(),
        "the clear stopped early"
    );
}
