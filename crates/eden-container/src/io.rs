//! Positioned reads, and the platform split behind them.
//!
//! **The storage layer memory-maps nothing and therefore contains no
//! `unsafe`**. Creating a `&[u8]` over a mapped file asserts to the Rust
//! abstract machine that those bytes do not change for the reference's
//! lifetime, and nothing enforces that: any other process, a backup agent, a
//! cloud-sync client or an antivirus doing an in-place remediation can modify
//! the file. That is a data race on non-atomic memory — undefined behaviour,
//! not merely "you might read stale bytes". The usual mitigation, a `// SAFETY:`
//! comment naming the invariant, is not available honestly, because the
//! invariant is *"no other program on this machine modifies this file"*.
//!
//! Nothing is lost by refusing: compressed blobs decompress into a fresh
//! buffer regardless, so mapping saves one `memcpy` of a few kilobytes out of
//! a pipeline that then does a full decode pass.
//!
//! Because **only** positioned reads are ever used, one `File` is shared by
//! every reader thread with no mutex: both underlying calls take `&self`.

use crate::error::ContainerError;
use crate::offset::ContainerOffset;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A file read only at explicit offsets.
///
/// Wraps the platform split: `FileExt::read_exact_at` on unix (`pread`, which
/// never touches the cursor) and `FileExt::seek_read` on Windows (an
/// `OVERLAPPED` read at an explicit offset). Windows has no `read_exact_at`,
/// so short reads are looped here rather than at every call site.
///
/// The `path` field is **not needed to read**. It is carried so this frame —
/// the one that still knows the path, the operation and the byte count — can
/// build the error, because twenty frames up none of that exists
/// (a bare `io::Error` may not cross a crate boundary).
#[derive(Debug)]
pub struct PositionedFile {
    file: File,
    path: Arc<PathBuf>,
}

impl PositionedFile {
    /// Opens `path` read-only.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] naming the path and `"open"`.
    pub fn open(path: &Path) -> Result<Self, ContainerError> {
        let file = File::open(path).map_err(|e| ContainerError::io("open", path, e))?;
        Ok(Self {
            file,
            path: Arc::new(path.to_path_buf()),
        })
    }

    /// Adopts an already-open handle.
    #[must_use]
    pub fn from_file(file: File, path: PathBuf) -> Self {
        Self {
            file,
            path: Arc::new(path),
        }
    }

    /// The path this reads, for diagnostics.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    /// The file's current length in bytes.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] naming the path and `"stat"`.
    pub fn len(&self) -> Result<u64, ContainerError> {
        self.file
            .metadata()
            .map(|m| m.len())
            .map_err(|e| ContainerError::io("stat", self.path.as_path(), e))
    }

    /// Whether the file is empty.
    ///
    /// # Errors
    ///
    /// As [`Self::len`].
    pub fn is_empty(&self) -> Result<bool, ContainerError> {
        Ok(self.len()? == 0)
    }

    /// Fills `buf` from `offset`, or fails.
    ///
    /// A short read is retried rather than accepted: `seek_read` and `pread`
    /// may both return fewer bytes than asked for, and a caller that treated
    /// that as success would decode a half-filled buffer.
    ///
    /// # Errors
    ///
    /// [`ContainerError::Io`] naming the path and `"read"`, including for an
    /// unexpected end of file.
    pub fn read_exact_at(
        &self,
        buf: &mut [u8],
        offset: ContainerOffset,
    ) -> Result<(), ContainerError> {
        let mut filled = 0usize;
        let mut at = offset;
        while filled < buf.len() {
            let (_, rest) = buf.split_at_mut(filled);
            let n = read_at(&self.file, rest, at.get())
                .map_err(|e| ContainerError::io("read", self.path.as_path(), e))?;
            if n == 0 {
                return Err(ContainerError::io(
                    "read",
                    self.path.as_path(),
                    std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
                ));
            }
            filled = filled.saturating_add(n);
            at = at.checked_add_len(n).ok_or_else(|| {
                ContainerError::io(
                    "read",
                    self.path.as_path(),
                    std::io::Error::from(std::io::ErrorKind::InvalidInput),
                )
            })?;
        }
        Ok(())
    }
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_read(buf, offset)
}

/// Reads a whole file into memory.
///
/// Used only for the superblock (1 KiB), an index snapshot (~4.8 MB) and a
/// delta log (capped at the checkpoint threshold). **Never for a segment**,
/// which is why there is no size guard here that would read as one: the three
/// callers are all bounded by construction, and a fourth caller is a review
/// question, not a runtime check.
///
/// # Errors
///
/// [`ContainerError::Io`] naming the path and the operation.
pub fn read_whole(path: &Path) -> Result<Vec<u8>, ContainerError> {
    std::fs::read(path).map_err(|e| ContainerError::io("read file", path, e))
}

#[cfg(test)]
mod tests {
    use super::PositionedFile;
    use crate::offset::ContainerOffset;
    use std::io::Write;

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("eden-io-test-{}-{name}", std::process::id()));
        let mut f = std::fs::File::create(&path).expect("create");
        f.write_all(bytes).expect("write");
        f.sync_all().expect("sync");
        path
    }

    #[test]
    fn reads_at_an_offset_without_disturbing_anything() {
        let path = temp_file("basic", b"0123456789");
        let pf = PositionedFile::open(&path).expect("open");
        let mut buf = [0u8; 4];
        pf.read_exact_at(&mut buf, ContainerOffset::new(3))
            .expect("read");
        assert_eq!(&buf, b"3456");
        // Reading again from the same handle at another offset must not
        // depend on where the last read left a cursor.
        pf.read_exact_at(&mut buf, ContainerOffset::new(0))
            .expect("read");
        assert_eq!(&buf, b"0123");
        assert_eq!(pf.len().expect("len"), 10);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_read_past_the_end_is_an_error_not_a_short_buffer() {
        let path = temp_file("short", b"abc");
        let pf = PositionedFile::open(&path).expect("open");
        let mut buf = [0u8; 8];
        assert!(pf.read_exact_at(&mut buf, ContainerOffset::new(0)).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn concurrent_positioned_reads_on_one_handle_do_not_interfere() {
        // std documents that the file pointer is still updated by `seek_read`, so
        // "one File shared by all reader threads with no mutex" deserves a test
        // rather than a citation.
        let payload: Vec<u8> = (0..=255u8).cycle().take(64 * 1024).collect();
        let path = temp_file("concurrent", &payload);
        let pf = std::sync::Arc::new(PositionedFile::open(&path).expect("open"));

        let mut handles = Vec::new();
        for t in 0..8u64 {
            let pf = std::sync::Arc::clone(&pf);
            let expect = payload.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..256u64 {
                    let at = t.wrapping_mul(256).wrapping_add(i).wrapping_mul(31) % 32_768;
                    let mut buf = [0u8; 512];
                    pf.read_exact_at(&mut buf, ContainerOffset::new(at))
                        .expect("read");
                    let start = usize::try_from(at).expect("64-bit");
                    let (_, rest) = expect.split_at(start);
                    let (want, _) = rest.split_at(512);
                    assert_eq!(&buf[..], want, "interference at offset {at}");
                }
            }));
        }
        for h in handles {
            h.join().expect("thread");
        }
        let _ = std::fs::remove_file(&path);
    }
}
