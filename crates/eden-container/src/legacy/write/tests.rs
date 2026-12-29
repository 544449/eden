//! The writer over in-memory fixture archives (never a real archive).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::io::{Cursor, Read, Seek, SeekFrom, Write};

use super::{ArchiveFile, ArchiveWriteError, delete_file, mft_crc, write_file};
use crate::legacy::LegacyArchive;
use crate::legacy::checksum::crc32;

const OTHER: u32 = 4242;
const OTHER_DATA: &[u8] = b"untouched";

fn entry(off: u64, size: u32, flags: u8, crc: u32) -> Vec<u8> {
    let mut e = Vec::new();
    e.extend_from_slice(&off.to_le_bytes());
    e.extend_from_slice(&size.to_le_bytes());
    e.extend_from_slice(&0_u16.to_le_bytes());
    e.push(flags);
    e.push(0);
    e.extend_from_slice(&0_u32.to_le_bytes());
    e.extend_from_slice(&crc.to_le_bytes());
    e
}

/// A valid archive: header, 17-entry MFT at 0x200 (16 reserved + one file),
/// directory at 0x400, the file at 0x600; block 512.
fn fixture() -> Vec<u8> {
    let (mft_at, dir_at, file_at) = (0x200_u64, 0x400_u64, 0x600_u64);
    let dir = [OTHER.to_le_bytes(), 16_u32.to_le_bytes()].concat();
    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&7_u32.to_le_bytes());
    mft.extend_from_slice(&0_u32.to_le_bytes());
    mft.extend_from_slice(&17_u32.to_le_bytes());
    mft.extend_from_slice(&[0; 8]);
    mft.extend(entry(0, 32, 3, 0));
    mft.extend(entry(dir_at, 8, 3, crc32(&dir)));
    mft.extend(entry(mft_at, 17 * 24, 3, 0));
    for _ in 4..16 {
        mft.extend([0; 24]);
    }
    mft.extend(entry(file_at, 9, 3, crc32(OTHER_DATA)));
    let crc = mft_crc(&mft);
    mft[3 * 24 + 0x14..3 * 24 + 0x18].copy_from_slice(&crc.to_le_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&0x1a4e_4133_u32.to_le_bytes());
    header.extend_from_slice(&0x20_u32.to_le_bytes());
    header.extend_from_slice(&0x200_u32.to_le_bytes());
    let hcrc = crc32(&header);
    header.extend_from_slice(&hcrc.to_le_bytes());
    header.extend_from_slice(&mft_at.to_le_bytes());
    header.extend_from_slice(&(17_u32 * 24).to_le_bytes());
    header.extend_from_slice(&0_u32.to_le_bytes());
    let mut file = vec![0_u8; 0x800];
    for (at, bytes) in [
        (0, header),
        (mft_at, mft),
        (dir_at, dir),
        (file_at, OTHER_DATA.to_vec()),
    ] {
        let at = usize::try_from(at).unwrap();
        file[at..at.checked_add(bytes.len()).unwrap()].copy_from_slice(&bytes);
    }
    file
}

fn read(bytes: &[u8], id: u32) -> Option<Vec<u8>> {
    let mut a = LegacyArchive::open(Cursor::new(bytes.to_vec())).expect("opens");
    a.find_mft_index(id)?;
    a.read_plain(id).ok()
}

#[test]
fn a_new_file_is_written_and_reads_back_with_the_rest_intact() {
    let mut f = Cursor::new(fixture());
    write_file(&mut f, 11, &[0xab; 0x49]).expect("writes");
    let bytes = f.into_inner();
    assert_eq!(read(&bytes, 11), Some(vec![0xab; 0x49]));
    assert_eq!(read(&bytes, OTHER).as_deref(), Some(OTHER_DATA));
    assert_eq!(&bytes[0x1c..0x20], &[0; 4], "the flag cleared");
    // It loads again: every CRC holds, the counter moved.
    let mut again = Cursor::new(bytes);
    write_file(&mut again, 11, b"second").expect("writes again");
    assert_eq!(read(&again.into_inner(), 11), Some(b"second".to_vec()));
}

#[test]
fn a_deleted_file_is_gone_and_a_missing_one_is_not_an_error() {
    let mut f = Cursor::new(fixture());
    write_file(&mut f, 11, b"record").expect("writes");
    assert!(delete_file(&mut f, 11).expect("deletes"));
    let bytes = f.into_inner();
    assert_eq!(read(&bytes, 11), None);
    assert_eq!(read(&bytes, OTHER).as_deref(), Some(OTHER_DATA));
    let mut f = Cursor::new(bytes.clone());
    assert!(!delete_file(&mut f, 11).expect("absent"));
    assert_eq!(f.into_inner(), bytes, "nothing written");
    // The freed entry is reused by the next new file.
    let mut f = Cursor::new(bytes);
    write_file(&mut f, 12, b"again").expect("writes");
    assert_eq!(read(&f.into_inner(), 12), Some(b"again".to_vec()));
}

#[test]
fn malformed_archives_are_refused_and_left_untouched() {
    let refuse = |mutate: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = fixture();
        mutate(&mut bytes);
        let before = bytes.clone();
        let mut f = Cursor::new(bytes);
        let err = write_file(&mut f, 11, b"x").expect_err("refused");
        assert_eq!(f.into_inner(), before, "untouched: {err}");
        err
    };
    assert!(
        matches!(refuse(&|b| b[0] = 0), ArchiveWriteError::Invalid(_)),
        "magic"
    );
    assert!(
        matches!(refuse(&|b| b[8] = 3), ArchiveWriteError::Invalid(_)),
        "block size"
    );
    assert!(matches!(
        refuse(&|b| b[0x1c] = 1),
        ArchiveWriteError::InProgress
    ));
    assert!(
        matches!(
            refuse(&|b| b[0x200 + 0x30] ^= 1),
            ArchiveWriteError::Invalid(_)
        ),
        "MFT CRC"
    );
    assert!(
        matches!(refuse(&|b| b[0x400] ^= 1), ArchiveWriteError::Invalid(_)),
        "directory CRC"
    );
    assert!(
        matches!(
            refuse(&|b| b.truncate(0x300)),
            ArchiveWriteError::Invalid(_)
        ),
        "MFT past the end"
    );
    assert!(
        matches!(refuse(&|b| b.truncate(16)), ArchiveWriteError::Io(_)),
        "no header"
    );
    let mut f = Cursor::new(fixture());
    assert!(matches!(
        write_file(&mut f, 0, b"x"),
        Err(ArchiveWriteError::FileIdZero)
    ));
    assert!(matches!(
        write_file(&mut f, 11, &vec![0; super::MAX_WRITE + 1]),
        Err(ArchiveWriteError::TooLarge(_))
    ));
}

/// A file whose chain has no stream 0 is refused before the header is marked.
/// Catches a refusal that leaves the archive "in progress": every later write
/// is then refused until the client repairs it.
#[test]
fn a_file_without_a_stream_0_is_refused_and_the_archive_left_untouched() {
    let mut before = fixture();
    before[0x38f] = 1; // the stream index of OTHER's one entry (the 17th)
    let crc = mft_crc(&before[0x200..0x398]);
    before[0x25c..0x260].copy_from_slice(&crc.to_le_bytes());
    let mut f = Cursor::new(before.clone());
    assert!(matches!(
        write_file(&mut f, OTHER, b"x"),
        Err(ArchiveWriteError::Invalid("the file has no stream 0"))
    ));
    assert_eq!(f.get_ref(), &before, "untouched");
    write_file(&mut f, 11, b"x").expect("another file still writes");
}

/// A file that fails every write after the first `ok` ones.
struct Failing {
    inner: Cursor<Vec<u8>>,
    ok: usize,
}

impl Read for Failing {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}
impl Seek for Failing {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}
impl Write for Failing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.ok == 0 {
            return Err(std::io::Error::other("the device went away"));
        }
        self.ok = self.ok.saturating_sub(1);
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl ArchiveFile for Failing {
    fn sync(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A crash at each step before the last leaves the old index whole: the
/// header still names the old MFT, every old extent unchanged, the flag set.
#[test]
fn a_write_that_stops_midway_leaves_the_old_index_intact() {
    let original = fixture();
    for ok in 1..5 {
        let mut f = Failing {
            inner: Cursor::new(original.clone()),
            ok,
        };
        assert!(
            write_file(&mut f, 11, b"record").is_err(),
            "stopped after {ok} writes"
        );
        let bytes = f.inner.into_inner();
        assert_eq!(
            &bytes[0x10..0x1c],
            &original[0x10..0x1c],
            "the old MFT named"
        );
        assert_eq!(bytes[0x1c] & 1, 1, "the flag left for the repair");
        assert_eq!(
            &bytes[0x200..0x800],
            &original[0x200..0x800],
            "old extents untouched"
        );
    }
}
