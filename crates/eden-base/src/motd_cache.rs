//! Eden's copy of the server's MOTD
//! file, the client's fileId 10 (`eden_client::session::motd`).
//!
//! The client writes the file into its archive and sends its CRC in `CtoA 35`
//! at every login. Eden never writes the archive, so it keeps the file in its own
//! profile folder (`AuthMotd.ini`), written when an
//! `AtoC 23` stream ends; a removal writes it empty (the client's deleted
//! file, CRC 0). With no copy of its own, Eden reads the archive's fileId 10.
//! Assumed: a retail install keeps the file there, so a current retail copy
//! needs no transfer.
//!
//! **Local only.** The file is the client's own, written at login; the file
//! service does not serve it. With no archive named there is nothing else to
//! read: Eden's container is never asked (a session serving it on demand
//! would send the id to the file service, and the sign-in would wait on it).

use std::path::{Path, PathBuf};

use eden_client::session::motd::{self, MotdFile};

/// The file's name in the profile folder (the server's own name for it).
const MOTD_FILE: &str = "AuthMotd.ini";

/// The MOTD file now: Eden's copy, else the named archive's; `None` without either.
pub fn read() -> Option<Vec<u8>> {
    read_with(
        crate::profile::data_file(MOTD_FILE),
        crate::profile::game_dat(),
        |dat| {
            let source = eden_client::setup::profile::game_source(None, Some(dat)).ok()?;
            motd::archive_copy(&*source)
        },
    )
}

/// `own` (Eden's copy) when it reads, else `archive` on the archive `dat` names; nothing
/// without an archive.
fn read_with(
    own: Option<PathBuf>,
    dat: Option<PathBuf>,
    archive: impl FnOnce(&Path) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    if let Some(bytes) = own.and_then(|path| std::fs::read(path).ok()) {
        return Some(bytes);
    }
    archive(&dat?)
}

/// `CtoA 35`'s value: the CRC-32 of [`read`]'s file, 0 without one.
pub fn crc() -> u32 {
    read().map_or(0, |bytes| motd::crc32(&bytes))
}

/// Keeps an `AtoC 23` stream's outcome. A write that fails is logged; the
/// next login then asks for the file again.
pub fn store(file: &MotdFile) {
    let Some(path) = crate::profile::data_file(MOTD_FILE) else {
        return;
    };
    let bytes: &[u8] = match file {
        MotdFile::Text(text) => text,
        MotdFile::Delete => &[],
    };
    if let Err(error) = std::fs::write(&path, bytes) {
        tracing::warn!(%error, "the server's MOTD was not kept");
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::read_with;

    /// The sign-in's MOTD read is local: with no archive named nothing is read; Eden's
    /// copy wins, else the named archive's. Fails when the archive is asked with none
    /// named.
    #[test]
    fn the_motd_is_read_from_local_files_only() {
        let mut asked = false;
        let none = read_with(None, None, |_| {
            asked = true;
            Some(vec![1])
        });
        assert_eq!(none, None);
        assert!(!asked, "no archive named: nothing else is asked");
        let dat = PathBuf::from(r"C:\Games\archive.dat");
        let from_archive = read_with(None, Some(dat.clone()), |at| {
            assert_eq!(at, dat.as_path());
            Some(vec![2])
        });
        assert_eq!(from_archive, Some(vec![2]));
        let dir = std::env::temp_dir().join(format!("eden-motd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let own = dir.join("AuthMotd.ini");
        std::fs::write(&own, [3_u8]).expect("written");
        assert_eq!(
            read_with(Some(own), Some(dat), |_| Some(vec![2])),
            Some(vec![3])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
