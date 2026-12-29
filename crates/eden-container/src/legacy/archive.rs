//! [`LegacyArchive`]: opens a legacy archive-shaped byte source, resolves
//! `fileId -> mftIndex` via the directory, walks a file's stream chain, and
//! returns a stream's raw (still-compressed) bytes.
//!
//! Generic over `R: Read + Seek` rather than tied to [`std::fs::File`]: the
//! real archive is a 4.2 GB file addressed by seek + bounded read, and the
//! synthetic tests build a small in-memory archive behind
//! [`std::io::Cursor<Vec<u8>>`], which implements the same traits. Nothing is
//! ever loaded into memory beyond the header, MFT, directory, and whichever
//! single stream is being read.

use super::checksum::crc32;
use super::directory::{self, DirIndex, DirectoryRecord};
use super::error::LegacyError;
use super::header::ArchiveHeader;
use super::mft::{self, MftEntry, MftTable};
use eden_core::SourceKey;
use std::io::{Read, Seek, SeekFrom};

/// Reserved MFT slot holding the file-id directory.
const DIRECTORY_MFT_INDEX: u32 = 2;

/// A still-compressed (or stored) payload read from the archive, plus the
/// metadata needed to decompress it later. Decompression itself is out of
/// scope for this reader.
#[derive(Debug, Clone)]
pub struct RawStream {
    /// The on-disk bytes, exactly as stored in the archive.
    pub bytes: Vec<u8>,
    /// `Stored` or `Compressed`.
    pub compression: Compression,
    /// The CRC-32 the archive recorded for these bytes. Already verified
    /// against `bytes` before this value is returned.
    pub crc32: u32,
}

impl RawStream {
    /// This file's plaintext: exactly what [`LegacyArchive::read_plain`]
    /// returns for the extent [`LegacyArchive::read_head_raw`] read.
    ///
    /// # Errors
    ///
    /// [`LegacyError::PlainTooLarge`] / [`LegacyError::Decompress`] as
    /// [`LegacyArchive::read_plain`], naming `file_id`.
    pub fn into_plain(self, file_id: u32) -> Result<Vec<u8>, LegacyError> {
        plaintext(self, Subject::File { file_id })
    }

    /// The first `len` bytes of [`Self::into_plain`]'s output (all of it when
    /// shorter), decoding only as far as they need (the map
    /// sweep reads five bytes of every file in the archive).
    ///
    /// The same trailer read and the same ceiling check as the whole decode,
    /// and the same decode steps up to the cut
    /// ([`eden_compress::decompress_prefix_into`]), so a prefix that reads is
    /// the whole plaintext's prefix and an error here is one the whole decode
    /// raises too. **It still allocates the declared length**: a match is
    /// checked against the whole output, so the decoder needs it. That is a
    /// zeroed allocation, not a decode.
    ///
    /// # Errors
    ///
    /// As [`Self::into_plain`], for the steps before the cut.
    pub fn plain_prefix(&self, file_id: u32, len: usize) -> Result<Vec<u8>, LegacyError> {
        match self.compression {
            Compression::Stored => Ok(self.bytes.get(..len).unwrap_or(&self.bytes).to_vec()),
            Compression::Compressed => {
                let subject = Subject::File { file_id };
                let (body, mut out) = compressed_body(&self.bytes, subject)?;
                eden_compress::decompress_prefix_into(body, &mut out, len, None)
                    .map_err(|_| subject.decompress("the extent would not decode"))?;
                out.truncate(len);
                Ok(out)
            }
        }
    }
}

/// The MFT entry's compression selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    /// `+0x0C == 0`: content stored verbatim.
    Stored,
    /// `+0x0C == 8`: content compressed. Decoding it is out of scope here.
    Compressed,
}

impl Compression {
    fn from_raw(v: u16) -> Result<Self, LegacyError> {
        match v {
            0 => Ok(Self::Stored),
            8 => Ok(Self::Compressed),
            other => Err(LegacyError::UnknownCompression(other)),
        }
    }
}

/// Aggregate measurements over the whole archive — what Eden's own container
/// is designed against.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// `entryCount` from the MFT header record (includes slot 0 itself).
    pub mft_entry_count: u32,
    /// Entries with `FLAG_ENTRY_USED` set.
    pub used_entries: u64,
    /// Entries with `FLAG_ENTRY_USED` clear (free slots).
    pub free_entries: u64,
    /// Used entries with `compression == 8`.
    pub compressed_entries: u64,
    /// Used entries with `compression == 0`.
    pub stored_entries: u64,
    /// Used entries whose `compression` is neither `0` nor `8`.
    pub other_compression_entries: u64,
    /// Live directory records (`fileId != 0` after the parse-time filter).
    pub directory_live_records: u64,
    /// Smallest on-disk size among used entries.
    pub min_size: u32,
    /// Largest on-disk size among used entries.
    pub max_size: u32,
    /// Sum of on-disk sizes among used entries.
    pub total_size: u64,
    /// Median on-disk size among used entries.
    pub median_size: u32,
    /// 90th-percentile on-disk size among used entries.
    pub p90_size: u32,
}

/// An opened legacy archive: header, MFT and directory loaded;
/// individual stream payloads read on demand.
///
/// # The five parser questions
///
/// 1. **Minimum valid input.** A 32-byte header whose `mftOffset`/`mftSize`
///    name a 24-byte MFT containing only the header record (`entryCount ==
///    1`) and no directory — [`ArchiveHeader::parse`] and `mft::parse`
///    accept this; [`LegacyArchive::open`] then fails with
///    [`LegacyError::MissingSystemEntry`] because slot 2 (the directory)
///    does not exist. A *usable* archive additionally needs system slots 1,
///    2 and 3 populated.
/// 2. **Maximum allocation.** Three buffers are ever sized from an
///    input-derived count: the MFT buffer (bounded against the real file
///    length by [`ArchiveHeader::parse`]), the directory buffer (bounded
///    against the real file length here, in [`LegacyArchive::open`]), and one
///    stream's payload per [`LegacyArchive::read_raw`] call (bounded against
///    the real file length at that call). Nothing sizes an allocation from a
///    count that has not first been checked against a real, already-known
///    byte length — never against another attacker-controlled field.
/// 3. **Truncation.** Every fixed-size read goes through
///    [`eden_core::Cursor`], which turns short input into
///    [`eden_core::CursorErrorKind::Truncated`] rather than panicking. Every
///    ranged file read (`read_at`) uses `read_exact`, so a short real file
///    surfaces as [`LegacyError::Io`], not a silently short buffer.
/// 4. **Unknown version.** The format carries no version field; `headerSize >=
///    0x20` is the only forward-compatibility affordance, and this reader
///    accepts any `headerSize` at or above that floor without interpreting
///    bytes past offset `0x20`.
/// 5. **Invalid offset.** Every offset this module uses — `mftOffset`,
///    the directory's `alloc.offset`, and each stream's `alloc.offset` — is
///    checked with `checked_add` against the real file length before any
///    seek or read is issued. A `nextMftIndex` link that would step outside the
///    parsed MFT array is [`LegacyError::ChainIndexOutOfRange`], not an
///    out-of-bounds `Vec` index (every MFT lookup goes through `Vec::get`,
///    never `[]`).
#[derive(Debug)]
pub struct LegacyArchive<R> {
    reader: R,
    header: ArchiveHeader,
    entries: MftTable,
    dir: DirIndex,
    file_len: u64,
}

/// Reads exactly `len` bytes at `offset`, bounding `len` against `file_len`
/// before allocating. `ctx` names the field being read, for the error.
fn checked_read_at<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    len: u32,
    file_len: u64,
    op: &'static str,
    out_of_bounds: impl FnOnce(u64, u32, u64) -> LegacyError,
) -> Result<Vec<u8>, LegacyError> {
    let end = offset.checked_add(u64::from(len));
    if !matches!(end, Some(end) if end <= file_len) {
        return Err(out_of_bounds(offset, len, file_len));
    }
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|e| LegacyError::io(op, e))?;
    let mut buf = vec![0u8; len as usize];
    reader
        .read_exact(&mut buf)
        .map_err(|e| LegacyError::io(op, e))?;
    Ok(buf)
}

impl LegacyArchive<std::fs::File> {
    /// Opens the archive at `path`.
    ///
    /// [`LegacyArchive::open`]'s convenience form, and it exists so the
    /// `io::Error` is wrapped **in this crate**: `LegacyError::io` is
    /// `pub(crate)`, so a caller outside cannot name the operation that
    /// failed and would have to invent an error class for "the file would not
    /// open". `eden-store`'s legacy source is the caller.
    ///
    /// # Errors
    ///
    /// [`LegacyError::Io`] if the file cannot be opened — **including the
    /// retail client holding it** with a share mode that excludes readers
    /// (Windows error 32), which is the common case on a machine where the
    /// game is running. Otherwise as [`LegacyArchive::open`].
    pub fn open_path(path: &std::path::Path) -> Result<Self, LegacyError> {
        let file = std::fs::File::open(path).map_err(|e| LegacyError::io("open Gw.dat", e))?;
        Self::open(file)
    }
}

impl<R: Read + Seek> LegacyArchive<R> {
    /// Opens an archive: reads and validates the header, the MFT, and the
    /// file-id directory. Does not read any file's payload — that happens
    /// lazily in [`LegacyArchive::read_raw`].
    ///
    /// # Errors
    ///
    /// See the module docs' five parser questions. Any structural problem in
    /// the header, MFT, or directory is a [`LegacyError`]; nothing panics,
    /// over-allocates, or reads out of bounds.
    pub fn open(mut reader: R) -> Result<Self, LegacyError> {
        let file_len = reader
            .seek(SeekFrom::End(0))
            .map_err(|e| LegacyError::io("seek to end", e))?;

        let header_bytes = checked_read_at(
            &mut reader,
            0,
            32,
            file_len,
            "read header",
            |offset, size, file_len| LegacyError::MftOutOfBounds {
                offset,
                size,
                file_len,
            },
        )?;
        let header = ArchiveHeader::parse(&header_bytes, file_len)?;

        let mft_bytes = checked_read_at(
            &mut reader,
            header.mft_offset,
            header.mft_size,
            file_len,
            "read mft",
            |offset, size, file_len| LegacyError::MftOutOfBounds {
                offset,
                size,
                file_len,
            },
        )?;
        let entries = mft::parse(&mft_bytes)?;

        let dir_entry = entries
            .get(usize::try_from(DIRECTORY_MFT_INDEX).unwrap_or(usize::MAX))
            .and_then(Option::as_ref)
            .copied()
            .ok_or(LegacyError::MissingSystemEntry(DIRECTORY_MFT_INDEX))?;

        let dir_bytes = checked_read_at(
            &mut reader,
            dir_entry.offset,
            dir_entry.size,
            file_len,
            "read directory",
            |offset, size, file_len| LegacyError::DirOutOfBounds {
                offset,
                size,
                file_len,
            },
        )?;
        let computed = crc32(&dir_bytes);
        if computed != dir_entry.crc {
            return Err(LegacyError::DirCrcMismatch {
                stored: dir_entry.crc,
                computed,
            });
        }
        let records = directory::parse(&dir_bytes)?;
        let dir = DirIndex::build(records)?;

        Ok(Self {
            reader,
            header,
            entries,
            dir,
            file_len,
        })
    }

    /// The parsed archive header.
    #[must_use]
    pub const fn header(&self) -> &ArchiveHeader {
        &self.header
    }

    /// Looks up the MFT slot a `fileId` resolves to — the head of its stream
    /// chain — via the directory.
    #[must_use]
    pub fn find_mft_index(&self, file_id: u32) -> Option<u32> {
        self.dir.find(file_id)
    }

    /// Borrows the MFT entry at `mft_index`, or `None` if the slot is out of
    /// range or is slot 0 (the header record, never a real entry).
    #[must_use]
    pub fn entry(&self, mft_index: u32) -> Option<&MftEntry> {
        let idx = usize::try_from(mft_index).ok()?;
        self.entries.get(idx)?.as_ref()
    }

    /// All real entries (slot 0 excluded), as `(mftIndex, entry)` pairs —
    /// the enumeration Eden's own container is measured against.
    pub fn mft_entries(&self) -> impl Iterator<Item = (u32, &MftEntry)> {
        self.entries.iter().enumerate().filter_map(|(i, e)| {
            let entry = e.as_ref()?;
            let idx = u32::try_from(i).ok()?;
            Some((idx, entry))
        })
    }

    /// Number of live directory records (distinct `fileId`s).
    #[must_use]
    pub fn directory_len(&self) -> usize {
        self.dir.len()
    }

    /// All live directory records — the raw `fileId -> mftIndex` mapping,
    /// for enumeration alongside [`LegacyArchive::mft_entries`].
    pub fn directory_records(&self) -> impl Iterator<Item = &DirectoryRecord> {
        self.dir.iter()
    }

    /// Reads one file's raw, still-compressed payload by `(fileId,
    /// streamIndex)`.
    ///
    /// Resolves `fileId` to the head of its stream chain via the directory,
    /// then walks `nextMftIndex` links looking for the entry whose
    /// `streamIndex` byte matches. The walk is
    /// bounded by the total entry count: a well-formed chain always reaches
    /// `nextMftIndex == 0` in at most that many hops, so exceeding it can
    /// only mean the chain cycles, which is reported as
    /// [`LegacyError::ChainLoop`] rather than looping forever.
    ///
    /// # Errors
    ///
    /// [`LegacyError::FileNotFound`], [`LegacyError::StreamNotFound`],
    /// [`LegacyError::ChainLoop`], [`LegacyError::ChainIndexOutOfRange`],
    /// [`LegacyError::EntryOutOfBounds`],
    /// [`LegacyError::PayloadCrcMismatch`], or [`LegacyError::Io`].
    pub fn read_raw(&mut self, key: SourceKey) -> Result<RawStream, LegacyError> {
        // `SourceKey` is `#[non_exhaustive]`; today it has exactly one
        // variant, but the match must still be total.
        let SourceKey::Archive { file_id, stream } = key else {
            return Err(LegacyError::UnsupportedSourceKey);
        };

        let head = self
            .find_mft_index(file_id)
            .ok_or(LegacyError::FileNotFound(file_id))?;
        let target = self.walk_chain(head, stream, file_id)?;
        let entry = self
            .entry(target)
            .copied()
            // Unreachable: `target` came from `walk_chain`, which only
            // returns slots already confirmed present via `self.entry`.
            .ok_or(LegacyError::ChainIndexOutOfRange {
                file_id,
                mft_index: target,
            })?;

        self.read_extent(target, entry)
    }

    /// Reads and verifies the extent one MFT entry describes.
    ///
    /// **The single place a payload is turned into bytes**, so the bounds
    /// check and the CRC check cannot be bypassed by adding an entry point:
    /// [`Self::read_raw`] and [`Self::read_plain_at_slot`] both come through
    /// here, and a third caller would too. Extracted rather than duplicated
    /// for exactly that reason.
    fn read_extent(&mut self, mft_index: u32, entry: MftEntry) -> Result<RawStream, LegacyError> {
        // The size is a field of an untrusted file, and the file's length
        // (4.2 GB retail) is no bound: refuse before allocating.
        if u64::from(entry.size) >= MAX_EXTENT_BYTES {
            return Err(LegacyError::EntryTooLarge {
                mft_index,
                size: entry.size,
                limit: MAX_EXTENT_BYTES,
            });
        }
        let bytes = checked_read_at(
            &mut self.reader,
            entry.offset,
            entry.size,
            self.file_len,
            "read stream payload",
            |offset, size, file_len| LegacyError::EntryOutOfBounds {
                mft_index,
                offset,
                size,
                file_len,
            },
        )?;

        let computed = crc32(&bytes);
        if computed != entry.crc {
            return Err(LegacyError::PayloadCrcMismatch {
                mft_index,
                stored: entry.crc,
                computed,
            });
        }

        let compression = Compression::from_raw(entry.compression)?;
        Ok(RawStream {
            bytes,
            compression,
            crc32: entry.crc,
        })
    }

    /// Walks the `nextMftIndex` chain from `head`, looking for the entry
    /// whose `streamIndex` byte equals `target_stream`.
    pub(crate) fn walk_chain(
        &self,
        head: u32,
        target_stream: u16,
        file_id: u32,
    ) -> Result<u32, LegacyError> {
        let max_hops = self.entries.len().saturating_add(1);
        let mut idx = head;
        for _ in 0..max_hops {
            let entry = self.entry(idx).ok_or(LegacyError::ChainIndexOutOfRange {
                file_id,
                mft_index: idx,
            })?;
            if u16::from(entry.stream_index) == target_stream {
                return Ok(idx);
            }
            if entry.next_mft_index == 0 {
                return Err(LegacyError::StreamNotFound {
                    file_id,
                    stream: target_stream,
                });
            }
            idx = entry.next_mft_index;
        }
        Err(LegacyError::ChainLoop {
            file_id,
            start: head,
        })
    }

    /// Reads one file id's **head stream** and returns its plaintext.
    ///
    /// # Why this exists, and why the head stream specifically
    ///
    /// An archive file id names a directory record whose MFT entry begins a
    /// **chain of streams**, and which stream you read decides what you get.
    /// For model `386733` the head is stream **2** and carries the geometry
    /// chunk `0x0FA0`; stream 0 of the same id is a different, smaller
    /// container carrying the `0x0BB8` family and no geometry.
    ///
    /// **The head is the renderable one, and it is what `ingest_legacy_archive`
    /// already stores**, so this method is that ingest's per-asset half: the
    /// same bytes under the same `file_id`, without building a container
    /// first. `eden-store`'s legacy source is the caller.
    ///
    /// **Decompression is here rather than in the caller because it has to
    /// be.** `eden-store` has no `eden-compress`
    /// edge (it never holds a compressed blob), so a caller in that
    /// crate cannot decode a `RawStream` itself. Returning plaintext is what
    /// makes the boundary hold.
    ///
    /// # Errors
    ///
    /// - [`LegacyError::FileNotFound`] if the directory does not name `file_id`,
    ///   or names an MFT slot holding no entry.
    /// - [`LegacyError::PlainTooLarge`] if the declared decoded length is at or
    ///   above [`MAX_PLAIN_BYTES`]. Checked **before** it sizes an allocation:
    ///   the length is a field of an untrusted file.
    /// - [`LegacyError::Decompress`] if the extent is too short to carry its
    ///   trailing length, or will not decode.
    /// - Anything [`Self::read_raw`] raises.
    pub fn read_plain(&mut self, file_id: u32) -> Result<Vec<u8>, LegacyError> {
        self.read_head_raw(file_id)?.into_plain(file_id)
    }

    /// [`Self::read_plain`]'s read half: the head stream's raw extent, CRC
    /// verified, **not yet decoded**. The decode is
    /// [`RawStream::into_plain`] (or [`RawStream::plain_prefix`]), which
    /// needs no `&mut self`, so a caller sharing the archive behind a lock
    /// can hold it for the read alone (`eden-store`'s legacy source).
    ///
    /// # Errors
    ///
    /// [`LegacyError::FileNotFound`] as [`Self::read_plain`], and anything
    /// [`Self::read_raw`] raises.
    pub fn read_head_raw(&mut self, file_id: u32) -> Result<RawStream, LegacyError> {
        let mft_index = self
            .find_mft_index(file_id)
            .ok_or(LegacyError::FileNotFound(file_id))?;
        let stream = self
            .entry(mft_index)
            .ok_or(LegacyError::FileNotFound(file_id))?
            .stream_index;
        self.read_raw(SourceKey::Archive {
            file_id,
            stream: u16::from(stream),
        })
    }

    /// Reads one **named stream** of a file as plaintext.
    ///
    /// [`Self::read_plain`] reads the head entry's own stream and is therefore
    /// head-only by construction. This takes the stream explicitly, which is
    /// the only supported way to reach a non-head stream — `plaintext` is
    /// private, so a caller with a [`RawStream`] from [`Self::read_raw`] could
    /// not decode it without reimplementing the trailing-`u32` rule.
    ///
    /// # There is no "whole file" to assemble
    ///
    /// A stream chain is **not** a split payload. Each stream is a complete,
    /// independently decodable extent: for file id `386733`, stream 0 decodes
    /// to 920,061 bytes of FFNA carrying chunks `[3000, 3002, 3003, 3001,
    /// 3006]` and stream 2 to 1,629,001 bytes carrying `[4000, 4005, 4009,
    /// 4001]`, and **both parse standalone**
    /// (`crates/eden-assets/tests/real_pregame_scene_files.rs`). Stream 2 is
    /// a local derivation of stream 0,
    /// not its continuation. So this
    /// returns one stream's bytes and never concatenates a chain; a function
    /// that did would produce a buffer no parser in the tree accepts.
    ///
    /// # Errors
    ///
    /// - [`LegacyError::FileNotFound`] if the directory does not name `file_id`.
    /// - [`LegacyError::StreamNotFound`] if the chain carries no such stream.
    /// - [`LegacyError::PlainTooLarge`] / [`LegacyError::Decompress`] as
    ///   [`Self::read_plain`].
    /// - Anything [`Self::read_raw`] raises, including the CRC check.
    pub fn read_plain_stream(&mut self, file_id: u32, stream: u16) -> Result<Vec<u8>, LegacyError> {
        let raw = self.read_raw(SourceKey::Archive { file_id, stream })?;
        plaintext(raw, Subject::File { file_id })
    }

    /// Reads the extent at one **MFT slot** as plaintext, bypassing the
    /// directory.
    ///
    /// # Why this exists, and what it is for
    ///
    /// Every other read path resolves through `find_mft_index`, so a payload
    /// is reachable only if the directory vouches for it. That makes *"is
    /// every container reachable from the directory?"* unanswerable without
    /// trusting the directory to answer it — benign on a good archive, and
    /// exactly wrong on a corrupt or hostile one, which is the case a
    /// container reader exists to survive.
    ///
    /// A retail archive has **used slots named by no directory record**,
    /// reachable only this way.
    ///
    /// # A non-first-stream slot is accepted, and returns a COMPLETE extent
    ///
    /// **It is not refused, because the premise for refusing it does not
    /// hold.** A continuation slot is not a fragment: it is another stream of
    /// some file's chain, and it decodes on its own to a complete payload. A
    /// caller sweeping for containers should filter on
    /// [`MftEntry::is_first_stream`] itself, which is public and already
    /// answers the question; a hard refusal here would instead make the
    /// non-head stream-0 extents unreadable, which is the very gap this method
    /// exists to close.
    ///
    /// What *is* refused is a slot holding no live entry, named as such.
    ///
    /// # A clean read whose higher-level parse fails is NOT corruption
    ///
    /// This layer's errors are exclusively about the *archive*: bounds, CRC,
    /// codec selector, declared length. They say nothing about whether the
    /// bytes satisfy a format above.
    ///
    /// The worked case is a map's stream 0. It decodes here without an error,
    /// and `MapChunks::parse` accepts it — yet `TerrainChunk::parse` fails,
    /// because stream 0 carries a *stripped* layout with no props. That is a
    /// fact about the content, not a fault, and nothing in [`LegacyError`] is
    /// raised for it. A caller must not read a downstream parse failure back as
    /// archive damage.
    ///
    /// # Errors
    ///
    /// - [`LegacyError::SlotOutOfRange`] if `mft_index` is past the MFT.
    /// - [`LegacyError::SlotNotUsed`] for slot 0 or a free slot.
    /// - [`LegacyError::SlotPlainTooLarge`] if the declared decoded length is
    ///   at or above [`MAX_PLAIN_BYTES`], checked **before** it sizes an
    ///   allocation — the same ceiling the file-keyed path enforces, asserted
    ///   on this path rather than assumed to survive it.
    /// - [`LegacyError::SlotDecompress`] if the extent will not decode.
    /// - [`LegacyError::EntryOutOfBounds`], [`LegacyError::PayloadCrcMismatch`]
    ///   (already slot-shaped), [`LegacyError::UnknownCompression`] or
    ///   [`LegacyError::Io`] from the shared extent read.
    pub fn read_plain_at_slot(&mut self, mft_index: u32) -> Result<Vec<u8>, LegacyError> {
        let slots = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        let idx = usize::try_from(mft_index)
            .map_err(|_| LegacyError::SlotOutOfRange { mft_index, slots })?;
        if idx >= self.entries.len() {
            return Err(LegacyError::SlotOutOfRange { mft_index, slots });
        }
        // `None` is slot 0 (the MFT header record); a `Some` whose USED bit is
        // clear is a free slot. Both are "no live entry", named as such rather
        // than as a missing file.
        let entry = self
            .entry(mft_index)
            .copied()
            .filter(MftEntry::is_used)
            .ok_or(LegacyError::SlotNotUsed { mft_index })?;

        let raw = self.read_extent(mft_index, entry)?;
        plaintext(raw, Subject::Slot { mft_index })
    }

    /// The three MFT slots that describe the archive's own structures, with
    /// the two checks that are genuinely independent.
    ///
    /// Slots 1, 2 and 3 are the archive header, the directory and the MFT
    /// itself. They carry `FLAG_ENTRY_USED` and `FLAG_FIRST_STREAM` and **no
    /// directory record names them**, which is why a directory-keyed sweep
    /// cannot see them and why a slot sweep must expect exactly three
    /// unnamed first-stream slots on a well-formed archive.
    ///
    /// **Only the MFT row is a real cross-check, and saying so is the point.**
    /// The header's `mftOffset`/`mftSize` were parsed from bytes `0x00..0x20`;
    /// slot 3 describes the same region from inside the MFT those fields point
    /// at. The two agreeing is two independent structures agreeing. The
    /// directory row is **tautological** — the directory was read *at* slot 2's
    /// offset and size, so it cannot disagree — and is reported for its numbers
    /// only, never as evidence.
    #[must_use]
    pub fn structural_slots(&self) -> StructuralSlots {
        let entry_stride: u64 = 24;
        let mft = self.entry(3).copied();
        StructuralSlots {
            header: self.entry(1).copied(),
            directory: self.entry(2).copied(),
            mft,
            // Independent: header field versus the MFT's own self-description.
            mft_offset_agrees: mft.is_some_and(|e| e.offset == self.header.mft_offset),
            mft_size_agrees: mft.is_some_and(|e| e.size == self.header.mft_size),
            // Independent: the declared MFT byte length versus the entry count
            // actually parsed out of it.
            mft_size_matches_entry_count: u64::from(self.header.mft_size)
                == u64::try_from(self.entries.len())
                    .unwrap_or(u64::MAX)
                    .saturating_mul(entry_stride),
        }
    }

    /// Aggregate measurements over the whole archive — entry counts, live
    /// versus free, compression split, and the on-disk size distribution.
    #[must_use]
    pub fn stats(&self) -> Stats {
        let mut sizes: Vec<u32> = Vec::new();
        let mut s = Stats {
            mft_entry_count: u32::try_from(self.entries.len()).unwrap_or(u32::MAX),
            directory_live_records: u64::try_from(self.directory_len()).unwrap_or(u64::MAX),
            ..Stats::default()
        };
        for (_, entry) in self.mft_entries() {
            if !entry.is_used() {
                s.free_entries = s.free_entries.saturating_add(1);
                continue;
            }
            s.used_entries = s.used_entries.saturating_add(1);
            match entry.compression {
                8 => s.compressed_entries = s.compressed_entries.saturating_add(1),
                0 => s.stored_entries = s.stored_entries.saturating_add(1),
                _ => s.other_compression_entries = s.other_compression_entries.saturating_add(1),
            }
            s.total_size = s.total_size.saturating_add(u64::from(entry.size));
            sizes.push(entry.size);
        }
        sizes.sort_unstable();
        if let (Some(&min), Some(&max)) = (sizes.first(), sizes.last()) {
            s.min_size = min;
            s.max_size = max;
        }
        s.median_size = percentile(&sizes, 50);
        s.p90_size = percentile(&sizes, 90);
        s
    }
}

/// The `p`th percentile (nearest-rank) of an already-sorted, non-empty
/// slice. `0` for an empty slice.
fn percentile(sorted: &[u32], p: u64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let len = sorted.len();
    let rank = u64::try_from(len)
        .unwrap_or(u64::MAX)
        .saturating_mul(p)
        .checked_div(100)
        .unwrap_or(0);
    let last = len.saturating_sub(1);
    let idx = usize::try_from(rank).unwrap_or(last).min(last);
    sorted.get(idx).copied().unwrap_or(0)
}

/// The largest plaintext [`LegacyArchive::read_plain`] will produce:
/// `0x3f0_0000` = **66,060,288 bytes, 63 MiB**.
///
/// The decimal is spelled out because **65,011,712 (62 MiB)**, a different
/// constant, is an easy misreading of the hex.
///
/// The same ceiling `crate::ingest` bounds a record against, restated here
/// rather than shared because the two are checking different things: ingest
/// bounds what it is willing to *store*, this bounds what an untrusted length
/// field may *allocate*. A retail archive's largest live payload is far below
/// it.
pub const MAX_PLAIN_BYTES: u64 = 0x3f0_0000;

/// The largest extent this reader reads, exclusive: an MFT entry's `size` at
/// or above it is refused before anything is allocated. Every extent a reader
/// can use decodes to less than [`MAX_PLAIN_BYTES`], and a compressed one is
/// shorter than its plaintext; the largest in a retail archive is about
/// 8.3 MiB.
pub const MAX_EXTENT_BYTES: u64 = MAX_PLAIN_BYTES;

/// Bytes of the trailer record a compressed extent ends with:
/// `{u16 size = 8, i16 tag = -0x7fff, u32 plaintext size}`.
const PLAIN_SIZE_TRAILER_LEN: usize = 8;

/// The record's first four bytes: `size = 8` then `tag = 0x8001` (`-0x7fff`),
/// both little-endian.
const PLAIN_SIZE_TRAILER_HEAD: [u8; 4] = [0x08, 0x00, 0x01, 0x80];

/// Turns a raw stream into its decoded payload.
///
/// **The decompressed length is carried in the extent's own trailer**, not in a
/// field of the MFT entry, and it is bounded before it sizes an allocation.
///
/// # The trailer is a record, and it is NOT part of the compressed stream
///
/// The extent ends with a list of records `{u16 size, i16 tag, value}`. The
/// record with tag `-0x7fff` has size 8 and carries the plaintext size. **The
/// trailer is excluded from the compressed length.**
///
/// Handing the **whole** extent, trailer included, to the decoder is
/// harmless whenever the lengths differ, because the decoder stops at its
/// output length. It is wrong exactly when the extent's total length equals
/// the plaintext length: the "equal lengths means stored" rule then copies the
/// still-compressed bytes verbatim. File 386729 has that shape: an 88-byte
/// extent over an 88-byte full-chain ATEX.
///
/// **Eden reads one record, at the end**: an extent that does not end with
/// exactly this 8-byte record is refused rather than guessed at.
fn plaintext(raw: RawStream, subject: Subject) -> Result<Vec<u8>, LegacyError> {
    match raw.compression {
        Compression::Stored => Ok(raw.bytes),
        Compression::Compressed => {
            let (body, mut out) = compressed_body(&raw.bytes, subject)?;
            eden_compress::decompress_into(body, &mut out, None)
                .map_err(|_| subject.decompress("the extent would not decode"))?;
            Ok(out)
        }
    }
}

/// A compressed extent's body and a zeroed buffer of its declared plaintext
/// length: [`plaintext`]'s and [`RawStream::plain_prefix`]'s shared trailer
/// read and ceiling check, so the two cannot refuse different extents.
fn compressed_body(extent: &[u8], subject: Subject) -> Result<(&[u8], Vec<u8>), LegacyError> {
    let (body, declared) = split_plain_size_trailer(extent)
        .ok_or_else(|| subject.decompress("no plaintext-size trailer record"))?;
    // The ceiling is checked before the length sizes anything: it is a
    // field of an untrusted file. Both entry points reach it here.
    if u64::from(declared) >= MAX_PLAIN_BYTES {
        return Err(subject.too_large(declared));
    }
    let size = usize::try_from(declared).map_err(|_| subject.too_large(declared))?;
    Ok((body, vec![0u8; size]))
}

/// Splits a compressed extent into its compressed body and the plaintext size
/// its trailer record `{u16 8, i16 0x8001, u32 plain}` declares, or `None` if
/// it does not end with that record.
///
/// **The body, not the whole extent, is what the decompressor takes**.
/// Public
/// for callers that hold a [`RawStream`] from [`LegacyArchive::read_raw`] and
/// decode it themselves, so none passes the trailer as compressed data.
/// Prefer
/// [`LegacyArchive::read_plain_stream`] where the raw stream is not needed.
///
/// Allocates nothing; the declared size is untrusted and must be bounded
/// before it sizes anything ([`MAX_PLAIN_BYTES`]).
#[must_use]
pub fn split_plain_size_trailer(extent: &[u8]) -> Option<(&[u8], u32)> {
    let at = extent.len().checked_sub(PLAIN_SIZE_TRAILER_LEN)?;
    let (body, trailer) = extent.split_at(at);
    let (head, value) = trailer.split_at(4);
    if head != PLAIN_SIZE_TRAILER_HEAD {
        return None;
    }
    let value: [u8; 4] = value.try_into().ok()?;
    Some((body, u32::from_le_bytes(value)))
}

/// What a decode failure is about, so the error names the key the caller
/// actually used.
///
/// A slot-keyed read has no file id, and reporting one would name a file that
/// does not exist.
/// The two arms carry the same two failures under slot- and file-shaped
/// variants rather than sharing one variant with an optional field.
#[derive(Clone, Copy)]
enum Subject {
    File { file_id: u32 },
    Slot { mft_index: u32 },
}

impl Subject {
    fn too_large(self, declared: u32) -> LegacyError {
        match self {
            Self::File { file_id } => LegacyError::PlainTooLarge {
                file_id,
                declared,
                limit: MAX_PLAIN_BYTES,
            },
            Self::Slot { mft_index } => LegacyError::SlotPlainTooLarge {
                mft_index,
                declared,
                limit: MAX_PLAIN_BYTES,
            },
        }
    }

    fn decompress(self, reason: &'static str) -> LegacyError {
        match self {
            Self::File { file_id } => LegacyError::Decompress { file_id, reason },
            Self::Slot { mft_index } => LegacyError::SlotDecompress { mft_index, reason },
        }
    }
}

/// The archive's three self-describing MFT slots, from
/// [`LegacyArchive::structural_slots`].
///
/// On the retail archive these are slot 1 = the 32-byte header, slot 2 = the
/// directory and slot 3 = the MFT, all `compression == 0` (stored), and they
/// are the only used first-stream slots no directory record names.
#[derive(Debug, Clone, Copy)]
pub struct StructuralSlots {
    /// Slot 1 — the archive header.
    pub header: Option<MftEntry>,
    /// Slot 2 — the file-id directory. Its size cannot disagree with what was
    /// read, so it carries no check; see the method docs.
    pub directory: Option<MftEntry>,
    /// Slot 3 — the MFT itself.
    pub mft: Option<MftEntry>,
    /// Slot 3's offset equals the header's `mftOffset`. **Independent.**
    pub mft_offset_agrees: bool,
    /// Slot 3's size equals the header's `mftSize`. **Independent.**
    pub mft_size_agrees: bool,
    /// The header's `mftSize` equals `parsed entry count * 24`. **Independent.**
    pub mft_size_matches_entry_count: bool,
}

impl StructuralSlots {
    /// Whether all three independent checks hold. The directory row is
    /// deliberately not part of this — it is tautological.
    #[must_use]
    pub const fn consistent(&self) -> bool {
        self.mft_offset_agrees && self.mft_size_agrees && self.mft_size_matches_entry_count
    }
}

#[cfg(test)]
mod tests;
