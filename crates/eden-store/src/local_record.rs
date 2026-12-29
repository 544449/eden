//! A small local record: a few bytes the client
//! keeps between runs, behind one trait with two stores. The caller owns the
//! bytes' meaning (the reconnect record is `eden-client`'s
//! `session::reconnect_data`); this module only reads, writes and deletes them.
//!
//! - [`GameDatRecord`]: a file of the client's own archive, by file id, as the
//!   client keeps it (its reconnect data: file `0xb`, `0x49` bytes; deleted on
//!   reconnect). Written and deleted through `eden_container::legacy::write`
//!   (the client's order: the header's flag, the data, the directory, the MFT,
//!   the header).
//! - [`FileRecord`]: the same bytes in a file of Eden's own (a settable path,
//!   by default in the profile), when Eden runs on its own container.
//!
//! # Parser questions
//!
//! - **Minimum valid input:** none here; the caller validates the bytes.
//! - **Maximum allocation:** [`MAX_RECORD`] bytes: a longer file reads as
//!   absent (an archive read is bounded by the archive's own length checks
//!   first).
//! - **Truncation, unknown version:** the caller's.

use std::io;
use std::path::PathBuf;

use eden_container::legacy::LegacyArchive;

/// The longest record either store hands back; longer reads as absent.
pub const MAX_RECORD: usize = 0x1000;

/// One small record of the client's, read, written and deleted whole.
pub trait LocalRecord: Send {
    /// The record's bytes; `None` when it is absent, unreadable or longer
    /// than [`MAX_RECORD`].
    fn read(&self) -> Option<Vec<u8>>;

    /// Replaces the record with `bytes`.
    ///
    /// # Errors
    ///
    /// The file system's error; [`io::ErrorKind::Unsupported`] where the
    /// store cannot write.
    fn write(&self, bytes: &[u8]) -> io::Result<()>;

    /// Removes the record; an absent record is not an error.
    ///
    /// # Errors
    ///
    /// As [`Self::write`].
    fn delete(&self) -> io::Result<()>;
}

/// The record in a file of Eden's own.
#[derive(Debug, Clone)]
pub struct FileRecord {
    path: PathBuf,
}

impl FileRecord {
    /// The record at `path`.
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl LocalRecord for FileRecord {
    fn read(&self) -> Option<Vec<u8>> {
        let len = std::fs::metadata(&self.path).ok()?.len();
        if usize::try_from(len).map_or(true, |len| len > MAX_RECORD) {
            return None;
        }
        std::fs::read(&self.path).ok()
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, bytes)
    }

    fn delete(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

/// The record as a file of the client's archive.
#[derive(Debug, Clone)]
pub struct GameDatRecord {
    dat: PathBuf,
    file_id: u32,
}

impl GameDatRecord {
    /// File `file_id` of the archive at `dat`.
    #[must_use]
    pub const fn new(dat: PathBuf, file_id: u32) -> Self {
        Self { dat, file_id }
    }
}

impl LocalRecord for GameDatRecord {
    fn read(&self) -> Option<Vec<u8>> {
        let mut archive = LegacyArchive::open_path(&self.dat).ok()?;
        let bytes = archive.read_plain(self.file_id).ok()?;
        (bytes.len() <= MAX_RECORD).then_some(bytes)
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.open_rw()?;
        eden_container::legacy::write::write_file(&mut file, self.file_id, bytes)
            .map_err(io::Error::other)
    }

    fn delete(&self) -> io::Result<()> {
        let Ok(mut file) = self.open_rw() else {
            return Ok(());
        };
        eden_container::legacy::write::delete_file(&mut file, self.file_id)
            .map(drop)
            .map_err(io::Error::other)
    }
}

impl GameDatRecord {
    /// The archive for reading and writing; never created (a missing
    /// archive is an error, not a new file).
    fn open_rw(&self) -> io::Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.dat)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use super::{FileRecord, GameDatRecord, LocalRecord, MAX_RECORD};

    #[test]
    fn a_file_record_round_trips_and_deletes() {
        let dir = std::env::temp_dir().join(format!("eden-local-record-{}", std::process::id()));
        let record = FileRecord::new(dir.join("sub").join("reconnect.dat"));
        assert_eq!(record.read(), None, "absent");
        record.write(&[1, 2, 3]).expect("write");
        assert_eq!(record.read(), Some(vec![1, 2, 3]));
        record.delete().expect("delete");
        assert_eq!(record.read(), None);
        record.delete().expect("an absent record deletes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_oversized_file_reads_as_absent() {
        let path =
            std::env::temp_dir().join(format!("eden-local-record-big-{}", std::process::id()));
        std::fs::write(&path, vec![0_u8; MAX_RECORD + 1]).expect("write");
        assert_eq!(FileRecord::new(path.clone()).read(), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_game_dat_record_without_an_archive_is_absent_and_never_created() {
        let path = std::env::temp_dir().join("eden-no-such-gw.dat");
        let record = GameDatRecord::new(path.clone(), 0xb);
        assert_eq!(record.read(), None);
        assert!(record.write(&[1]).is_err(), "no archive to write into");
        assert!(record.delete().is_ok(), "nothing to delete");
        assert!(!path.exists(), "never created");
    }
}
