//! The read-only role: a container on storage
//! that takes no writes opens and reads, and refuses the writer as
//! `ContainerError::ReadOnly`, without touching `LOCK`.
//!
//! The fixture is a container directory nobody may create a file in: unix
//! `chmod 555`, Windows a deny ACE for Everyone on "write data / add file" and
//! "append data / add subdirectory" (`icacls`, `(WD,AD)`, not inherited, so
//! the files already inside stay readable *and writable*). That last part is
//! the point of choosing it: `LOCK` itself can still be opened for write, so a
//! writer without the probe would be **taken** here, not refused. The gate
//! for a whole write-protected volume (a mounted ISO or VHD) is not this
//! test.

use crate::common;

use common::{TempDir, pseudorandom};
use eden_container::container::{Container, ContainerOptions};
use eden_container::error::ContainerError;
use eden_core::AssetId;
use std::path::{Path, PathBuf};

/// Makes `dir` refuse new entries until dropped.
struct WriteProtect(PathBuf);

impl WriteProtect {
    /// `None` when the fixture does not hold on this machine (a unix root
    /// user ignores mode bits): the caller then says it skipped.
    #[allow(clippy::expect_used)] // a helper, not a `#[test]` body
    fn new(dir: &Path) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555))
                .expect("chmod 555");
        }
        #[cfg(windows)]
        {
            let status = std::process::Command::new("icacls")
                .arg(dir)
                .args(["/deny", "*S-1-1-0:(WD,AD)"])
                .output()
                .expect("icacls runs");
            assert!(status.status.success(), "icacls /deny: {status:?}");
        }
        let guard = Self(dir.to_path_buf());
        // The fixture is checked, not assumed: a file must not be creatable.
        let canary = dir.join("fixture-canary");
        if std::fs::File::create(&canary).is_ok() {
            let _ = std::fs::remove_file(&canary);
            return None;
        }
        Some(guard)
    }
}

impl Drop for WriteProtect {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("icacls")
                .arg(&self.0)
                .args(["/remove:d", "*S-1-1-0"])
                .output();
        }
    }
}

fn options() -> ContainerOptions {
    ContainerOptions {
        segment_bytes_log2: 20,
        session: 0xA14,
    }
}

/// A container with one asset, closed cleanly, so `LOCK` exists with the
/// writer's pid in it.
#[expect(clippy::expect_used, reason = "a test helper, not a `#[test]` body")]
fn written(root: &Path, id: AssetId, payload: &[u8]) {
    Container::create(root, options()).expect("create");
    let c = Container::open(root).expect("open");
    let mut w = c.open_writer().expect("writer");
    w.put_and_commit(id, payload).expect("put");
    w.close().expect("close");
}

/// **A read-only container opens, reads, and the writer is `ReadOnly`, with no election.**
///
/// Fails on an `open_writer` without the probe: `LOCK` and the open segment are
/// still writable under this fixture, so a writer is **taken** (`Ok`) and
/// `LOCK` is rewritten with this pid. Fails on a probe failure mapped to `Io`
/// or `WriterLocked` (the variant assertion), and on a probe made at `open`
/// that a reader would fail on (the read assertions come first).
///
/// Fails when the `is_read_only()` check is deleted from
/// `Container::open_writer` (the variant assertion: it is `Ok`), or when it
/// returns `ContainerError::WriterLocked` instead.
#[test]
fn a_container_that_takes_no_writes_reads_and_refuses_the_writer_as_read_only() {
    let dir = TempDir::new("read-only");
    let root = dir.path().join("eden.container");
    let id = AssetId::from_raw(0x4d2);
    let payload = pseudorandom(14, 4096);
    written(&root, id, &payload);
    let lock_before = std::fs::read(root.join("LOCK")).expect("LOCK after a close");

    let Some(_protect) = WriteProtect::new(&root) else {
        println!("SKIPPED -- NOT A PASS: this user can write a protected folder (root?)");
        return;
    };

    let c = Container::open(&root).expect("a read-only container opens");
    assert_eq!(c.read(id).expect("readers read"), payload);
    assert!(c.verify().is_ok(), "verify only reads");

    assert!(
        c.is_read_only(),
        "the probe finds the directory refuses writes"
    );
    let error = c.open_writer().expect_err("no writer on read-only storage");
    assert!(
        matches!(error, ContainerError::ReadOnly { ref path } if path == &root),
        "{error:?}"
    );
    // No election, no retry: asking again is the same answer, and LOCK was
    // never opened for write (on Windows that open truncates it).
    assert!(matches!(
        c.open_writer(),
        Err(ContainerError::ReadOnly { .. })
    ));
    assert_eq!(
        std::fs::read(root.join("LOCK")).expect("LOCK"),
        lock_before,
        "LOCK untouched"
    );
    // Readers keep reading after the refusal.
    assert_eq!(c.read(id).expect("still reads"), payload);
}

/// **The control: a writable container is not read-only, and the probe
/// leaves nothing behind.**
///
/// Fails on a probe that reads a permission bit or the read-only attribute
/// rather than writing (a fresh temp directory has neither set, so it would
/// pass; the second container below sets the attribute on Windows), on a probe
/// file left in the directory, and on a probe that collides with itself when
/// asked twice in one process.
///
/// Fails without the `remove_file` in `directory_takes_writes` (the listing
/// assertion).
#[test]
fn a_writable_container_is_not_read_only_and_the_probe_leaves_nothing() {
    let dir = TempDir::new("writable");
    let root = dir.path().join("eden.container");
    let id = AssetId::from_raw(7);
    written(&root, id, b"seven");
    let listing = |p: &Path| -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = std::fs::read_dir(p)
            .expect("list")
            .map(|e| e.expect("entry").file_name())
            .collect();
        names.sort();
        names
    };
    let before = listing(&root);

    let first = Container::open(&root).expect("open");
    let second = Container::open(&root).expect("open again");
    assert!(!first.is_read_only());
    assert!(
        !second.is_read_only(),
        "two probes in one process do not collide"
    );
    assert_eq!(listing(&root), before, "no probe file is left");
    let w = first
        .open_writer()
        .expect("a writable container has a writer");
    w.close().expect("close");

    // Windows ignores the read-only attribute on a folder; the probe writes,
    // so it is not fooled by it.
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(&root).expect("meta").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&root, permissions.clone()).expect("set");
        let third = Container::open(&root).expect("open");
        let read_only = third.is_read_only();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&root, permissions).expect("unset");
        assert!(!read_only, "the attribute does not stop writes");
    }
}
