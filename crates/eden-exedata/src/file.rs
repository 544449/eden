//! Reading the executable off disk, with a size cap.
//!
//! [`crate::pe::PeImage`] is a view over bytes the caller already holds, so
//! the one allocation it cannot bound is the file itself. Every game executable
//! reader goes through [`read_exe`]: a path that names the wrong file (the
//! 4.2 GB archive, say) is refused before it is read, not after.
//!
//! Maximum allocation: [`MAX_EXE_BYTES`] per path held (the read is
//! shared, [`read_exe`]). A file that grows between the size check and the
//! read is still stopped at the cap.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// The largest file [`read_exe`] reads: 64 MiB. A retail `Gw.exe` is about 10 MB.
pub const MAX_EXE_BYTES: u64 = 64 * 1024 * 1024;

/// Why [`read_exe`] did not return the file.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadExeError {
    /// The file would not open or read. Carries the OS error's text.
    #[error("{reason}")]
    Io {
        /// The I/O error, as text.
        reason: String,
    },
    /// The file is larger than the cap.
    #[error("{len} bytes is over the {cap}-byte cap for an executable")]
    TooLarge {
        /// The size found (at least `cap + 1`).
        len: u64,
        /// The cap it was read against.
        cap: u64,
    },
}

/// A file's stamp: its length and modification time. A path whose stamp
/// moved is read again.
type Stamp = (u64, Option<SystemTime>);

/// The last read of each path, so each table's `from_exe` does not read the
/// file again.
type Reads = HashMap<PathBuf, (Stamp, Arc<[u8]>)>;

/// The whole file at `path`, if it is at most [`MAX_EXE_BYTES`].
///
/// Read once per path and shared: a later call takes the held bytes while
/// the file's length and modification time are unchanged, and reads again
/// when either moved. A failed read is not held.
///
/// # Errors
///
/// [`ReadExeError`].
pub fn read_exe(path: &Path) -> Result<Arc<[u8]>, ReadExeError> {
    static READS: OnceLock<Mutex<Reads>> = OnceLock::new();
    let stamp = |meta: &std::fs::Metadata| (meta.len(), meta.modified().ok());
    let now = std::fs::metadata(path)
        .map_err(|e| ReadExeError::Io {
            reason: e.to_string(),
        })
        .map(|meta| stamp(&meta))?;
    let reads = READS.get_or_init(Mutex::default);
    // A reader that panicked left a whole map: entries are inserted whole.
    let held = reads
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(path)
        .filter(|(at, _)| *at == now)
        .map(|(_, bytes)| Arc::clone(bytes));
    if let Some(bytes) = held {
        return Ok(bytes);
    }
    // Read outside the lock: two first readers of one path both read, and
    // the later insert wins (same bytes).
    let bytes: Arc<[u8]> = read_capped(path, MAX_EXE_BYTES)?.into();
    reads
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(path.to_path_buf(), (now, Arc::clone(&bytes)));
    Ok(bytes)
}

/// [`read_exe`] with the cap given.
fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, ReadExeError> {
    let io = |e: std::io::Error| ReadExeError::Io {
        reason: e.to_string(),
    };
    let file = std::fs::File::open(path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    if len > cap {
        return Err(ReadExeError::TooLarge { len, cap });
    }
    let mut out = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    // One byte past the cap tells a file that grew since the check.
    file.take(cap.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(io)?;
    let read = u64::try_from(out.len()).unwrap_or(u64::MAX);
    if read > cap {
        return Err(ReadExeError::TooLarge { len: read, cap });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    /// A file of `len` zero bytes in the temp directory, removed on drop.
    struct Temp(std::path::PathBuf);

    impl Temp {
        fn new(name: &str, len: usize) -> Self {
            let path = std::env::temp_dir()
                .join(format!("eden-exedata-{}-{name}.bin", std::process::id()));
            std::fs::write(&path, vec![0_u8; len]).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_file_at_the_cap_reads_and_one_byte_over_is_refused() {
        let at = Temp::new("at", 64);
        assert_eq!(read_capped(&at.0, 64).unwrap().len(), 64);
        let over = Temp::new("over", 65);
        assert_eq!(
            read_capped(&over.0, 64),
            Err(ReadExeError::TooLarge { len: 65, cap: 64 })
        );
        assert!(matches!(
            read_exe(Path::new("no/such/Gw.exe")),
            Err(ReadExeError::Io { .. })
        ));
        assert_eq!(MAX_EXE_BYTES, 64 << 20);
    }

    /// A second read of an unchanged file is the held bytes; a file that changed length is read
    /// again. Fails when a held read is given out without comparing the file's stamp.
    #[test]
    fn a_second_read_shares_the_bytes_until_the_file_changes() {
        let exe = Temp::new("shared", 2);
        let first = read_exe(&exe.0).unwrap();
        let second = read_exe(&exe.0).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        std::fs::write(&exe.0, [0_u8; 3]).unwrap();
        assert_eq!(read_exe(&exe.0).unwrap().len(), 3);
    }
}
