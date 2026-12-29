//! Writing and deleting one small file of an
//! archive the way the client does:
//!
//! 1. the header's flag bit 0 set and its 16-byte tail written at `0x10`
//!    (modification in progress);
//! 2. the data written to a **new** extent; its entry gets offset, size,
//!    compression 0, CRC-32 (the old extent freed, deferred);
//! 3. the directory written whole to a new extent, entry 2 updated;
//! 4. the MFT written whole to a new extent: entry 0's counter `+1`, its
//!    count, entry 3 updated, CRC over the MFT less entry 3;
//! 5. the header's tail rewritten: the new MFT's offset and size, the flag
//!    cleared.
//!
//! So every byte the old index names stays intact until step 5: a crash before
//! it leaves the old archive with the flag set, which the client repairs on
//! open. Each step is synced before the next.
//!
//! **Assumed / Eden's:** space comes from the gaps the old **and** new indexes
//! leave, else the file's end, block-aligned; a new MFT entry reuses a free one
//! (`flags & 1 == 0`, index ≥ 16) else is appended; a deleted file's entries
//! and directory record are zeroed (the reader skips both); one stream (0) per
//! file written.
//!
//! # Refusals (nothing is written)
//!
//! A header, MFT or directory that fails its own checks (magic, sizes, the
//! three CRCs), a modification already in progress (flag bit 0), file id 0, a
//! file of more than [`MAX_WRITE`] bytes, a file that is there without a
//! stream 0.

use std::io::{Read, Seek, SeekFrom, Write};

use super::checksum::crc32;

/// The largest file this writer stores (a small record's writer, not an
/// asset importer).
pub const MAX_WRITE: usize = 0x1_0000;
/// The first MFT index a file may use.
const FIRST_FILE: usize = 16;
/// An MFT entry's size.
const ENTRY: usize = 24;
/// The header's size and its tail's offset.
const HEADER: usize = 32;
const TAIL: u64 = 0x10;
/// Entry flags.
const USED: u8 = 1;
const FIRST: u8 = 2;
/// The MFT header record's magic (`"Mft\x1a"`).
const MFT_MAGIC: [u8; 4] = *b"Mft\x1a";
/// The system entries: the directory and the MFT.
const DIR_INDEX: usize = 2;
const MFT_INDEX: usize = 3;
/// The largest MFT or directory this reads (the retail ones are ~4 MiB and
/// ~1.4 MiB).
const MAX_INDEX_BYTES: u64 = 64 << 20;

/// Why a write was refused or failed.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveWriteError {
    /// The file system.
    #[error("archive write: {0}")]
    Io(#[from] std::io::Error),
    /// The archive does not pass its own checks.
    #[error("archive write: not a valid archive ({0})")]
    Invalid(&'static str),
    /// Its header says a modification is in progress.
    #[error("archive write: a modification is already in progress")]
    InProgress,
    /// File id 0.
    #[error("archive write: file id 0")]
    FileIdZero,
    /// Larger than [`MAX_WRITE`].
    #[error("archive write: {0} bytes is too large")]
    TooLarge(usize),
}

/// The file the archive lives in; `sync` makes the writes so far durable.
pub trait ArchiveFile: Read + Write + Seek {
    /// Flushes the writes so far to the device.
    ///
    /// # Errors
    ///
    /// The file system's.
    fn sync(&mut self) -> std::io::Result<()>;
}

impl ArchiveFile for std::fs::File {
    fn sync(&mut self) -> std::io::Result<()> {
        self.sync_data()
    }
}

impl ArchiveFile for std::io::Cursor<Vec<u8>> {
    fn sync(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    let mut w = [0_u8; 4];
    if let Some(s) = at.checked_add(4).and_then(|e| b.get(at..e)) {
        w.copy_from_slice(s);
    }
    u32::from_le_bytes(w)
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut w = [0_u8; 8];
    if let Some(s) = at.checked_add(8).and_then(|e| b.get(at..e)) {
        w.copy_from_slice(s);
    }
    u64::from_le_bytes(w)
}

fn put(b: &mut [u8], at: usize, src: &[u8]) {
    if let Some(d) = at.checked_add(src.len()).and_then(|e| b.get_mut(at..e)) {
        d.copy_from_slice(src);
    }
}

/// The MFT checksum: the MFT less entry 3 (bytes `0x48..0x60`).
fn mft_crc(mft: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(mft.get(..0x48).unwrap_or_default());
    h.update(mft.get(0x60..).unwrap_or_default());
    h.finalize()
}

/// The loaded index.
struct Index {
    block: u64,
    flags: u32,
    mft: Vec<u8>,
    dir: Vec<u8>,
    /// Every extent the archive as loaded names, kept until step 5.
    used: Vec<(u64, u64)>,
    end: u64,
}

impl Index {
    fn entries(&self) -> usize {
        self.mft.len().checked_div(ENTRY).unwrap_or(0)
    }

    fn entry(&self, i: usize) -> &[u8] {
        let at = i.saturating_mul(ENTRY);
        self.mft
            .get(at..at.saturating_add(ENTRY))
            .unwrap_or_default()
    }

    fn load(f: &mut impl ArchiveFile) -> Result<Self, ArchiveWriteError> {
        let end = f.seek(SeekFrom::End(0))?;
        let mut header = [0_u8; HEADER];
        f.seek(SeekFrom::Start(0))?;
        f.read_exact(&mut header)?;
        let magic = u32_at(&header, 0);
        if magic & 0xFFFF_FF00 != 0x1A4E_4100 || u32_at(&header, 4) != 0x20 {
            return Err(ArchiveWriteError::Invalid("header magic or size"));
        }
        let block = u64::from(u32_at(&header, 8));
        if block == 0 || !block.is_power_of_two() || block > 0x1_0000 {
            return Err(ArchiveWriteError::Invalid("block size"));
        }
        if crc32(header.get(..12).unwrap_or_default()) != u32_at(&header, 12) {
            return Err(ArchiveWriteError::Invalid("header CRC"));
        }
        let flags = u32_at(&header, 0x1c);
        if flags & 1 != 0 {
            return Err(ArchiveWriteError::InProgress);
        }
        let (mft_off, mft_len) = (u64_at(&header, 0x10), u64::from(u32_at(&header, 0x18)));
        let mft = read_extent(f, mft_off, mft_len, end)?;
        let n = mft.len().checked_div(ENTRY).unwrap_or(0);
        if mft.len() % ENTRY != 0 || n <= MFT_INDEX || mft.get(..4) != Some(&MFT_MAGIC[..]) {
            return Err(ArchiveWriteError::Invalid("MFT shape"));
        }
        if u32_at(&mft, 0x0c) as usize != n {
            return Err(ArchiveWriteError::Invalid("MFT count"));
        }
        if mft_crc(&mft) != u32_at(&mft, MFT_INDEX * ENTRY + 0x14) {
            return Err(ArchiveWriteError::Invalid("MFT CRC"));
        }
        let mut ix = Self {
            block,
            flags,
            mft,
            dir: Vec::new(),
            used: Vec::new(),
            end,
        };
        let d = ix.entry(DIR_INDEX).to_vec();
        let dir = read_extent(f, u64_at(&d, 0), u64::from(u32_at(&d, 8)), end)?;
        if dir.len() % 8 != 0 || crc32(&dir) != u32_at(&d, 0x14) {
            return Err(ArchiveWriteError::Invalid("directory size or CRC"));
        }
        ix.dir = dir;
        ix.used.push((0, HEADER as u64));
        for i in 1..n {
            let e = ix.entry(i);
            let size = u64::from(u32_at(e, 8));
            if e.get(0xe).is_some_and(|&fl| fl & USED != 0) && size > 0 {
                let off = u64_at(e, 0);
                ix.used.push((off, off.saturating_add(size)));
            }
        }
        Ok(ix)
    }

    /// A block-aligned extent of `len` bytes no extent touches (old or new).
    fn alloc(&mut self, len: u64) -> u64 {
        let need = len.max(1).div_ceil(self.block).saturating_mul(self.block);
        self.used.sort_unstable();
        let mut at = 0_u64;
        for &(from, to) in &self.used {
            if from >= at.saturating_add(need) {
                break;
            }
            at = at.max(to.div_ceil(self.block).saturating_mul(self.block));
        }
        let end = self.end.div_ceil(self.block).saturating_mul(self.block);
        if at.saturating_add(need) > end {
            at = at.max(end);
        }
        self.used.push((at, at.saturating_add(need)));
        self.end = self.end.max(at.saturating_add(need));
        at
    }

    /// The head entry of `file_id` and its directory record's index.
    fn find(&self, file_id: u32) -> Option<(usize, usize)> {
        (0..self.dir.len().checked_div(8).unwrap_or(0)).find_map(|k| {
            let at = k.saturating_mul(8);
            (u32_at(&self.dir, at) == file_id)
                .then(|| (u32_at(&self.dir, at.saturating_add(4)) as usize, k))
        })
    }

    /// The chain's stream-0 entry, bounded.
    fn stream0(&self, head: usize) -> Option<usize> {
        let mut i = head;
        for _ in 0..self.entries() {
            let e = self.entry(i);
            if e.get(0xf) == Some(&0) {
                return Some(i);
            }
            i = u32_at(e, 0x10) as usize;
            if i == 0 || i >= self.entries() {
                return None;
            }
        }
        None
    }

    fn set_entry(&mut self, i: usize, off: u64, size: u32, crc: u32) {
        let at = i.saturating_mul(ENTRY);
        put(&mut self.mft, at, &off.to_le_bytes());
        put(&mut self.mft, at.saturating_add(8), &size.to_le_bytes());
        put(&mut self.mft, at.saturating_add(0xc), &0_u16.to_le_bytes());
        put(&mut self.mft, at.saturating_add(0x14), &crc.to_le_bytes());
    }

    /// A free entry (index ≥ 16), else a new one at the end.
    fn new_entry(&mut self) -> usize {
        let n = self.entries();
        if let Some(i) =
            (FIRST_FILE..n).find(|&i| self.entry(i).get(0xe).is_some_and(|f| f & USED == 0))
        {
            return i;
        }
        self.mft.extend_from_slice(&[0; ENTRY]);
        n
    }

    /// Steps 3-5.
    fn commit(mut self, f: &mut impl ArchiveFile) -> Result<(), ArchiveWriteError> {
        let dir_len = self.dir.len() as u64;
        let dir_at = self.alloc(dir_len);
        write_at(f, dir_at, &self.dir)?;
        let dir_crc = crc32(&self.dir);
        self.set_entry(DIR_INDEX, dir_at, len32(self.dir.len())?, dir_crc);
        let count = len32(self.entries())?;
        let counter = u32_at(&self.mft, 4).wrapping_add(1).max(1);
        put(&mut self.mft, 4, &counter.to_le_bytes());
        put(&mut self.mft, 0x0c, &count.to_le_bytes());
        let mft_len = self.mft.len() as u64;
        let mft_at = self.alloc(mft_len);
        let mft_crc = mft_crc(&self.mft);
        self.set_entry(MFT_INDEX, mft_at, len32(self.mft.len())?, mft_crc);
        write_at(f, mft_at, &self.mft)?;
        f.sync()?;
        let mut tail = [0_u8; 16];
        put(&mut tail, 0, &mft_at.to_le_bytes());
        put(&mut tail, 8, &len32(self.mft.len())?.to_le_bytes());
        put(&mut tail, 12, &(self.flags & !1).to_le_bytes());
        write_at(f, TAIL, &tail)?;
        f.sync()?;
        Ok(())
    }
}

fn len32(n: usize) -> Result<u32, ArchiveWriteError> {
    u32::try_from(n).map_err(|_| ArchiveWriteError::Invalid("an index past 4 GiB"))
}

fn read_extent(
    f: &mut impl ArchiveFile,
    off: u64,
    len: u64,
    end: u64,
) -> Result<Vec<u8>, ArchiveWriteError> {
    if len > MAX_INDEX_BYTES || off.checked_add(len).is_none_or(|e| e > end) {
        return Err(ArchiveWriteError::Invalid(
            "an index extent out of the file",
        ));
    }
    let mut b =
        vec![0_u8; usize::try_from(len).map_err(|_| ArchiveWriteError::Invalid("extent size"))?];
    f.seek(SeekFrom::Start(off))?;
    f.read_exact(&mut b)?;
    Ok(b)
}

fn write_at(f: &mut impl ArchiveFile, off: u64, bytes: &[u8]) -> Result<(), ArchiveWriteError> {
    f.seek(SeekFrom::Start(off))?;
    f.write_all(bytes)?;
    Ok(())
}

/// Step 1: the header's flag set.
fn begin(f: &mut impl ArchiveFile, ix: &Index) -> Result<(), ArchiveWriteError> {
    let mut tail = [0_u8; 4];
    put(&mut tail, 0, &(ix.flags | 1).to_le_bytes());
    write_at(f, 0x1c, &tail)?;
    f.sync()?;
    Ok(())
}

/// Writes `data` as file `file_id` (stream 0, stored), creating it if absent.
///
/// # Errors
///
/// See the module docs' refusals; an I/O error mid-way leaves the flag set
/// (the client repairs it).
pub fn write_file(
    f: &mut impl ArchiveFile,
    file_id: u32,
    data: &[u8],
) -> Result<(), ArchiveWriteError> {
    if file_id == 0 {
        return Err(ArchiveWriteError::FileIdZero);
    }
    if data.len() > MAX_WRITE {
        return Err(ArchiveWriteError::TooLarge(data.len()));
    }
    let mut ix = Index::load(f)?;
    // Looked up before `begin`: a refusal writes nothing.
    let existing = match ix.find(file_id) {
        Some((head, _)) => Some(
            ix.stream0(head)
                .ok_or(ArchiveWriteError::Invalid("the file has no stream 0"))?,
        ),
        None => None,
    };
    begin(f, &ix)?;
    let entry = if let Some(i) = existing {
        i
    } else {
        let i = ix.new_entry();
        let at = i.saturating_mul(ENTRY);
        put(&mut ix.mft, at, &[0; ENTRY]);
        put(&mut ix.mft, at.saturating_add(0xe), &[USED | FIRST, 0]);
        let records = ix.dir.len().checked_div(8).unwrap_or(0);
        let slot = (0..records).find(|&k| u32_at(&ix.dir, k.saturating_mul(8)) == 0);
        let record = [file_id.to_le_bytes(), len32(i)?.to_le_bytes()].concat();
        match slot {
            Some(k) => put(&mut ix.dir, k.saturating_mul(8), &record),
            None => ix.dir.extend_from_slice(&record),
        }
        i
    };
    let at = if data.is_empty() {
        0
    } else {
        ix.alloc(data.len() as u64)
    };
    if !data.is_empty() {
        write_at(f, at, data)?;
    }
    ix.set_entry(entry, at, len32(data.len())?, crc32(data));
    ix.commit(f)
}

/// Deletes file `file_id`: its directory record and, unless another record
/// shares them (a hard link), its chain's entries. `false` when absent
/// (nothing written).
///
/// # Errors
///
/// See the module docs' refusals.
pub fn delete_file(f: &mut impl ArchiveFile, file_id: u32) -> Result<bool, ArchiveWriteError> {
    if file_id == 0 {
        return Err(ArchiveWriteError::FileIdZero);
    }
    let mut ix = Index::load(f)?;
    let Some((head, record)) = ix.find(file_id) else {
        return Ok(false);
    };
    begin(f, &ix)?;
    put(&mut ix.dir, record.saturating_mul(8), &[0; 8]);
    let shared = (0..ix.dir.len().checked_div(8).unwrap_or(0)).any(|k| {
        let at = k.saturating_mul(8);
        u32_at(&ix.dir, at.saturating_add(4)) as usize == head && u32_at(&ix.dir, at) != 0
    });
    if !shared {
        let mut i = head;
        for _ in 0..ix.entries() {
            if i < FIRST_FILE || i >= ix.entries() {
                break;
            }
            let next = u32_at(ix.entry(i), 0x10) as usize;
            put(&mut ix.mft, i.saturating_mul(ENTRY), &[0; ENTRY]);
            if next == 0 {
                break;
            }
            i = next;
        }
    }
    ix.commit(f)?;
    Ok(true)
}

#[cfg(test)]
mod tests;
