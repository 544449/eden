use super::*;
use crate::legacy::checksum::crc32;
use crate::legacy::mft::{FLAG_ENTRY_USED, FLAG_FIRST_STREAM};
use std::io::Cursor as IoCursor;

/// Builds a minimal, fully valid synthetic archive in memory:
/// header -> mft(header + 3 system entries + 1 user entry) -> directory.
///
/// Layout (block-aligned at 512 for readability, not required by the
/// format beyond `mftOffset + mftSize <= file_len`):
///   0x000        32-byte archive header
///   0x200        MFT (header record + 4 entries = 5 * 24 = 120 bytes)
///   0x400        directory (1 live record = 8 bytes)
///   0x600        the one user file's payload ("hello!!!", 8 bytes, stored)
fn build_synthetic_archive(user_file_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut file = vec![0u8; 0x800];
    for (at, bytes) in synthetic_segments(user_file_id, payload, [0x200, 0x400, 0x600]) {
        write_at(&mut file, at, &bytes);
    }
    file
}

/// [`build_synthetic_archive`]'s four pieces as `(file offset, bytes)`:
/// the header at 0, then the MFT, the directory and the payload at
/// `[mft, dir, payload]`, which may lie anywhere in a `u64` file.
fn synthetic_segments(
    user_file_id: u32,
    payload: &[u8],
    [mft_offset, dir_offset, payload_offset]: [u64; 3],
) -> [(u64, Vec<u8>); 4] {
    let mft_entry_count = 5u32; // header(0) + entry1(header) + dir(2) + mft(3) + user(4)
    let mft_size = mft_entry_count * 24;

    // --- MFT ---
    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0x922Fu32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&mft_entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(mft.len(), 24);

    // entry 1: the header itself (offset 0, size 32) — not exercised by
    // these tests, filled with plausible values.
    push_entry(&mut mft, 0, 32, 0, FLAG_ENTRY_USED, 0, 0, crc32(&[0u8; 32]));
    // entry 2: the directory.
    let dir_bytes = build_directory(user_file_id, 4);
    push_entry(
        &mut mft,
        dir_offset,
        u32::try_from(dir_bytes.len()).unwrap(),
        0,
        FLAG_ENTRY_USED,
        0,
        0,
        crc32(&dir_bytes),
    );
    // entry 3: the mft itself — filled in after the fact isn't needed
    // for these tests, use a placeholder that's internally consistent.
    push_entry(&mut mft, mft_offset, mft_size, 0, FLAG_ENTRY_USED, 0, 0, 0);
    // entry 4: the one user file, stream 0, head of its (trivial) chain.
    push_entry(
        &mut mft,
        payload_offset,
        u32::try_from(payload.len()).unwrap(),
        0, // stored
        FLAG_ENTRY_USED | FLAG_FIRST_STREAM,
        0, // stream 0
        0, // end of chain
        crc32(payload),
    );
    assert_eq!(u32::try_from(mft.len()).unwrap(), mft_size);

    let header = header(mft_offset, mft_size);

    [
        (0, header),
        (mft_offset, mft),
        (dir_offset, dir_bytes),
        (payload_offset, payload.to_vec()),
    ]
}

/// The 32-byte archive header naming the MFT at `mft_offset`.
fn header(mft_offset: u64, mft_size: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(32);
    header.extend_from_slice(&0x1a4e_4133u32.to_le_bytes());
    header.extend_from_slice(&0x20u32.to_le_bytes());
    header.extend_from_slice(&0x200u32.to_le_bytes());
    let crc = crc32(&header);
    header.extend_from_slice(&crc.to_le_bytes());
    header.extend_from_slice(&mft_offset.to_le_bytes());
    header.extend_from_slice(&mft_size.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(header.len(), 32);
    header
}

/// A `Read + Seek` file of `len` bytes, zero but for `segments`
/// (`(offset, bytes)`); the gaps are never allocated, so a file past
/// 4 GiB costs its segments only.
struct SparseImage {
    len: u64,
    segments: Vec<(u64, Vec<u8>)>,
    pos: u64,
}

impl std::io::Read for SparseImage {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.len.saturating_sub(self.pos);
        let n = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let out = &mut buf[..n];
        out.fill(0);
        let end = self.pos.checked_add(u64::try_from(n).unwrap()).unwrap();
        for (at, bytes) in &self.segments {
            let seg_end = at.checked_add(u64::try_from(bytes.len()).unwrap()).unwrap();
            let (from, to) = (self.pos.max(*at), end.min(seg_end));
            if from < to {
                let dst = usize::try_from(from.checked_sub(self.pos).unwrap()).unwrap();
                let src = usize::try_from(from.checked_sub(*at).unwrap()).unwrap();
                let len = usize::try_from(to.checked_sub(from).unwrap()).unwrap();
                out[dst..][..len].copy_from_slice(&bytes[src..][..len]);
            }
        }
        self.pos = end;
        Ok(n)
    }
}

impl std::io::Seek for SparseImage {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let pos = match from {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek out of range")
        })?;
        Ok(self.pos)
    }
}

/// A retail archive is past `2^32`. An archive whose MFT, directory and payload
/// all sit past 4 GiB opens and reads at the full `u64` offset; the decoy at
/// the payload's offset mod `2^32` is what a `u32` truncation would read (a CRC
/// mismatch).
///
/// Fails when `checked_read_at` seeks to `offset & 0xFFFF_FFFF`.
#[test]
fn an_archive_past_4_gib_reads_at_its_full_offsets() {
    const PAST_4_GIB: u64 = 0x1_0000_0000 + 0x1000;
    let payload = b"past4gib";
    let offsets = [PAST_4_GIB, PAST_4_GIB + 0x200, PAST_4_GIB + 0x400];
    let wrapped = offsets[2] & u64::from(u32::MAX);
    let mut segments = synthetic_segments(1234, payload, offsets).to_vec();
    segments.push((wrapped, b"wrapped!".to_vec()));
    let image = SparseImage {
        len: offsets[2] + 0x200,
        segments,
        pos: 0,
    };

    let mut archive = LegacyArchive::open(image).expect("opens past 4 GiB");
    assert_eq!(archive.header().mft_offset, PAST_4_GIB);
    assert_eq!(archive.find_mft_index(1234), Some(4));
    assert_eq!(archive.entry(4).map(|e| e.offset), Some(offsets[2]));
    let raw = archive
        .read_raw(SourceKey::Archive {
            file_id: 1234,
            stream: 0,
        })
        .expect("reads the payload past 4 GiB");
    assert_eq!(raw.bytes, payload);
}

/// An MFT entry declaring an extent at the read limit, inside a file long
/// enough to hold it, is refused before the read: its size is a field of an
/// untrusted file, and the file's length is no bound. Catches the extent
/// allocated and read, then refused by its CRC.
#[test]
fn an_extent_at_the_limit_is_refused_before_it_is_read() {
    let offsets = [0x200, 0x400, 0x600];
    let mut segments = synthetic_segments(1234, b"declared", offsets).to_vec();
    let huge = u32::try_from(MAX_EXTENT_BYTES).unwrap();
    // Entry 4's `size` field: 24 bytes an entry, the size after the u64 offset.
    segments[1].1[4 * 24 + 8..][..4].copy_from_slice(&huge.to_le_bytes());
    let image = SparseImage {
        len: offsets[2] + u64::from(huge) + 0x200,
        segments,
        pos: 0,
    };
    let mut archive = LegacyArchive::open(image).expect("opens");
    let err = archive
        .read_raw(SourceKey::Archive {
            file_id: 1234,
            stream: 0,
        })
        .unwrap_err();
    assert!(
        matches!(err, LegacyError::EntryTooLarge { mft_index: 4, .. }),
        "{err}"
    );
}

fn build_directory(user_file_id: u32, user_mft_index: u32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&user_file_id.to_le_bytes());
    b.extend_from_slice(&user_mft_index.to_le_bytes());
    b
}

#[allow(clippy::too_many_arguments)]
fn push_entry(
    out: &mut Vec<u8>,
    offset: u64,
    size: u32,
    compression: u16,
    flags: u8,
    stream_index: u8,
    next_mft_index: u32,
    crc: u32,
) {
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&compression.to_le_bytes());
    out.push(flags);
    out.push(stream_index);
    out.extend_from_slice(&next_mft_index.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
}

fn write_at(file: &mut [u8], offset: u64, bytes: &[u8]) {
    let start = usize::try_from(offset).unwrap();
    let end = start.checked_add(bytes.len()).unwrap();
    file[start..end].copy_from_slice(bytes);
}

#[test]
fn open_a_valid_synthetic_archive_and_read_a_stream() {
    let payload = b"hello!!!";
    let bytes = build_synthetic_archive(1234, payload);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert_eq!(archive.find_mft_index(1234), Some(4));
    assert_eq!(archive.directory_len(), 1);

    let raw = archive
        .read_raw(SourceKey::Archive {
            file_id: 1234,
            stream: 0,
        })
        .unwrap();
    assert_eq!(raw.bytes, payload);
    assert_eq!(raw.compression, Compression::Stored);
}

#[test]
fn an_unknown_file_id_or_stream_is_not_found() {
    let bytes = build_synthetic_archive(1234, b"hello!!!");
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();
    let mut read = |file_id, stream| {
        archive
            .read_raw(SourceKey::Archive { file_id, stream })
            .unwrap_err()
    };
    assert!(matches!(read(9999, 0), LegacyError::FileNotFound(9999)));
    assert!(matches!(
        read(1234, 9),
        LegacyError::StreamNotFound {
            file_id: 1234,
            stream: 9
        }
    ));
}

#[test]
fn missing_directory_system_entry_is_rejected() {
    // A header + MFT with only the header record (entryCount == 1): no
    // system slots at all, so slot 2 (the directory) is missing.
    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&1u32.to_le_bytes()); // entryCount = 1
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(mft.len(), 24);

    let mut file = header(32, 24);
    file.extend_from_slice(&mft);

    let err = LegacyArchive::open(IoCursor::new(file)).unwrap_err();
    assert!(matches!(err, LegacyError::MissingSystemEntry(2)));
}

#[test]
fn a_stream_chain_that_loops_is_rejected_not_hung() {
    // Two entries whose nextMftIndex point at each other, neither
    // carrying the requested stream, so the walk must detect the cycle.
    const MFT_OFFSET: u64 = 0x200;
    const DIR_OFFSET: u64 = 0x400;
    let file_id = 55u32;

    let mft_entry_count = 6u32; // header(0) + 1,2,3 system + 4,5 the looping pair
    let mft_size = mft_entry_count * 24;

    let dir_bytes = build_directory(file_id, 4); // head = slot 4

    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&mft_entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());

    push_entry(&mut mft, 0, 32, 0, FLAG_ENTRY_USED, 0, 0, crc32(&[0u8; 32]));
    push_entry(
        &mut mft,
        DIR_OFFSET,
        u32::try_from(dir_bytes.len()).unwrap(),
        0,
        FLAG_ENTRY_USED,
        0,
        0,
        crc32(&dir_bytes),
    );
    push_entry(&mut mft, MFT_OFFSET, mft_size, 0, FLAG_ENTRY_USED, 0, 0, 0);
    // slot 4: stream index 1 (not the target), points to slot 5.
    push_entry(
        &mut mft,
        0,
        0,
        0,
        FLAG_ENTRY_USED | FLAG_FIRST_STREAM,
        1,
        5,
        0,
    );
    // slot 5: stream index 2 (not the target either), points back to 4.
    push_entry(&mut mft, 0, 0, 0, FLAG_ENTRY_USED, 2, 4, 0);
    assert_eq!(u32::try_from(mft.len()).unwrap(), mft_size);

    let mut file = vec![0u8; 0x600];
    write_at(&mut file, 0, &header(MFT_OFFSET, mft_size));
    write_at(&mut file, MFT_OFFSET, &mft);
    write_at(&mut file, DIR_OFFSET, &dir_bytes);

    let mut archive = LegacyArchive::open(IoCursor::new(file)).unwrap();
    let err = archive
        .read_raw(SourceKey::Archive { file_id, stream: 0 }) // stream 0 exists nowhere in the loop
        .unwrap_err();
    assert!(matches!(err, LegacyError::ChainLoop { file_id: 55, .. }));
}

#[test]
fn stats_reports_used_free_and_size_distribution() {
    let payload = b"12345678";
    let bytes = build_synthetic_archive(1, payload);
    let archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();
    let stats = archive.stats();
    assert_eq!(stats.mft_entry_count, 5);
    assert_eq!(stats.used_entries, 4);
    assert_eq!(stats.free_entries, 0);
    assert_eq!(stats.directory_live_records, 1);
    assert!(stats.max_size >= stats.min_size);
}

/// A file whose chain is head(stream 2) -> slot 5(stream 0), mirroring the
/// retail shape: real records can have a non-zero head stream and a stream-0
/// continuation that no directory record names.
///
/// `head_compression`/`head_payload` are parameters so the ceiling test can
/// make the *continuation* a compressed extent with a hostile length.
fn build_two_stream_archive(
    file_id: u32,
    head_payload: &[u8],
    tail_payload: &[u8],
    tail_compression: u16,
    tail_crc_override: Option<u32>,
) -> Vec<u8> {
    const MFT_OFFSET: u64 = 0x200;
    const DIR_OFFSET: u64 = 0x400;
    const HEAD_OFFSET: u64 = 0x600;
    const TAIL_OFFSET: u64 = 0x700;

    let mft_entry_count = 6u32; // header(0) + hdr(1) + dir(2) + mft(3) + head(4) + tail(5)
    let mft_size = mft_entry_count * 24;
    let mut file = vec![0u8; 0x800];

    let mut mft = Vec::new();
    mft.extend_from_slice(b"Mft\x1a");
    mft.extend_from_slice(&0x922Fu32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&mft_entry_count.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());
    mft.extend_from_slice(&0u32.to_le_bytes());

    push_entry(&mut mft, 0, 32, 0, FLAG_ENTRY_USED, 0, 0, crc32(&[0u8; 32]));
    let dir_bytes = build_directory(file_id, 4);
    push_entry(
        &mut mft,
        DIR_OFFSET,
        u32::try_from(dir_bytes.len()).unwrap(),
        0,
        FLAG_ENTRY_USED,
        0,
        0,
        crc32(&dir_bytes),
    );
    push_entry(&mut mft, MFT_OFFSET, mft_size, 0, FLAG_ENTRY_USED, 0, 0, 0);
    // slot 4: the head, stream 2, chaining to slot 5.
    push_entry(
        &mut mft,
        HEAD_OFFSET,
        u32::try_from(head_payload.len()).unwrap(),
        0,
        FLAG_ENTRY_USED | FLAG_FIRST_STREAM,
        2,
        5,
        crc32(head_payload),
    );
    // slot 5: stream 0, a continuation no directory record names.
    push_entry(
        &mut mft,
        TAIL_OFFSET,
        u32::try_from(tail_payload.len()).unwrap(),
        tail_compression,
        FLAG_ENTRY_USED,
        0,
        0,
        tail_crc_override.unwrap_or_else(|| crc32(tail_payload)),
    );
    assert_eq!(u32::try_from(mft.len()).unwrap(), mft_size);

    write_at(&mut file, 0, &header(MFT_OFFSET, mft_size));
    write_at(&mut file, MFT_OFFSET, &mft);
    write_at(&mut file, DIR_OFFSET, &dir_bytes);
    write_at(&mut file, HEAD_OFFSET, head_payload);
    write_at(&mut file, TAIL_OFFSET, tail_payload);
    file
}

/// **`RawStream::plain_prefix` is `into_plain`'s prefix, or
/// the same refusal**, at each cut, over the extents a sweep meets: a
/// stored one, a compressed one the stored rule copies, a compressed one the
/// Huffman branch decodes (garbage: it may fail past a cut, which is the one
/// allowed difference), one declaring a length at the ceiling, and one with no
/// trailer.
///
/// **Fails if** `out.truncate(len)` is dropped (the prefix comes back whole),
/// or if the prefix is decoded into a buffer of `len` bytes (the equal-length
/// extent is refused as compressed-longer-than-output, or copied wrong).
#[test]
fn a_plain_prefix_is_the_plaintexts_prefix_or_the_same_refusal() {
    fn compressed(body: &[u8], declared: u32) -> RawStream {
        let mut bytes = body.to_vec();
        bytes.extend_from_slice(&PLAIN_SIZE_TRAILER_HEAD);
        bytes.extend_from_slice(&declared.to_le_bytes());
        RawStream {
            bytes,
            compression: Compression::Compressed,
            crc32: 0,
        }
    }
    let map_head = b"ffna\x03 and then the rest of a map".to_vec();
    let garbage: Vec<u8> = (0u8..40).map(|b| b.wrapping_mul(37) & 0x0F).collect();
    let len = |v: &[u8]| u32::try_from(v.len()).unwrap();
    let cases = [
        (
            "stored",
            RawStream {
                bytes: map_head.clone(),
                compression: Compression::Stored,
                crc32: 0,
            },
        ),
        ("equal-length", compressed(&map_head, len(&map_head))),
        ("huffman garbage", compressed(&garbage, 4096)),
        (
            "at the ceiling",
            compressed(&map_head, u32::try_from(MAX_PLAIN_BYTES).unwrap()),
        ),
        (
            "no trailer",
            RawStream {
                bytes: map_head.clone(),
                compression: Compression::Compressed,
                crc32: 0,
            },
        ),
    ];
    let mut read = 0;
    for (name, raw) in cases {
        let whole = raw.clone().into_plain(7).map_err(|e| e.to_string());
        for cut in [0, 1, 4, 5, 6, map_head.len(), 5000] {
            let prefix = raw.plain_prefix(7, cut).map_err(|e| e.to_string());
            match (&whole, &prefix) {
                (Ok(plain), _) => assert_eq!(
                    prefix,
                    Ok(plain.get(..cut).unwrap_or(plain).to_vec()),
                    "{name} cut {cut}"
                ),
                (Err(refused), Err(also)) => assert_eq!(also, refused, "{name} cut {cut}"),
                // The whole decode failed past the cut: a sweep then
                // decodes a candidate whole and skips it, as before.
                (Err(_), Ok(_)) => {}
            }
            read += usize::from(prefix.is_ok());
        }
    }
    assert!(
        read >= 14,
        "stored and equal-length read at every cut: {read}"
    );
}

#[test]
fn read_plain_stream_reaches_a_non_head_stream_that_read_plain_cannot() {
    // Fails if `read_plain_stream` resolves the head's stream index instead of
    //     the caller's.
    let bytes = build_two_stream_archive(77, b"HEADHEAD", b"tail0000", 0, None);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert_eq!(archive.read_plain(77).unwrap(), b"HEADHEAD");
    assert_eq!(archive.read_plain_stream(77, 2).unwrap(), b"HEADHEAD");
    assert_eq!(archive.read_plain_stream(77, 0).unwrap(), b"tail0000");
}

#[test]
fn read_plain_at_slot_returns_a_complete_extent_for_a_continuation_slot() {
    // Fails if a slot read refuses a non-first-stream slot, or returns a
    //     fragment rather than that slot's whole extent.
    let bytes = build_two_stream_archive(77, b"HEADHEAD", b"tail0000", 0, None);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert!(!archive.entry(5).unwrap().is_first_stream());
    assert_eq!(archive.read_plain_at_slot(5).unwrap(), b"tail0000");
    assert_eq!(archive.read_plain_at_slot(4).unwrap(), b"HEADHEAD");
}

#[test]
fn a_slot_keyed_read_names_the_slot_rather_than_inventing_a_file_id() {
    let bytes = build_two_stream_archive(77, b"HEADHEAD", b"tail0000", 0, None);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    // Past the end of the MFT.
    assert!(matches!(
        archive.read_plain_at_slot(99).unwrap_err(),
        LegacyError::SlotOutOfRange {
            mft_index: 99,
            slots: 6
        }
    ));
    // Slot 0 is the MFT header record, never a real entry.
    assert!(matches!(
        archive.read_plain_at_slot(0).unwrap_err(),
        LegacyError::SlotNotUsed { mft_index: 0 }
    ));
}

#[test]
fn the_crc_check_survives_the_slot_entry_point() {
    // Fails if `read_plain_at_slot` reads the extent without going through
    //     `read_extent`.
    let bytes = build_two_stream_archive(77, b"HEADHEAD", b"tail0000", 0, Some(0xdead_beef));
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert!(matches!(
        archive.read_plain_at_slot(5).unwrap_err(),
        LegacyError::PayloadCrcMismatch {
            mft_index: 5,
            stored: 0xdead_beef,
            ..
        }
    ));
    // ... and the file-keyed path refuses the same extent, so the two
    // entry points cannot disagree about whether bytes are acceptable.
    assert!(matches!(
        archive.read_plain_stream(77, 0).unwrap_err(),
        LegacyError::PayloadCrcMismatch { mft_index: 5, .. }
    ));
}

#[test]
fn the_plaintext_ceiling_survives_the_slot_entry_point() {
    // Fails if the slot path sizes an allocation from the extent's trailing
    //     `u32` without checking MAX_PLAIN_BYTES first. Without the check this
    //     allocates ~4 GiB from an 8-byte input. The trailer record `{8,
    //     0x8001, u32::MAX}`.
    let hostile = [0x08u8, 0x00, 0x01, 0x80, 0xff, 0xff, 0xff, 0xff];
    let bytes = build_two_stream_archive(77, b"HEADHEAD", &hostile, 8, None);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert!(matches!(
        archive.read_plain_at_slot(5).unwrap_err(),
        LegacyError::SlotPlainTooLarge {
            mft_index: 5,
            declared: u32::MAX,
            limit: MAX_PLAIN_BYTES,
        }
    ));
    // The file-keyed twin reports the same fault against the file id.
    assert!(matches!(
        archive.read_plain_stream(77, 0).unwrap_err(),
        LegacyError::PlainTooLarge {
            file_id: 77,
            declared: u32::MAX,
            ..
        }
    ));
}

#[test]
fn a_compressed_extent_too_short_for_a_trailing_length_is_named_by_key() {
    let short = [0u8, 1, 2]; // three bytes: no room for the trailing u32
    let bytes = build_two_stream_archive(77, b"HEADHEAD", &short, 8, None);
    let mut archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();

    assert!(matches!(
        archive.read_plain_at_slot(5).unwrap_err(),
        LegacyError::SlotDecompress { mft_index: 5, .. }
    ));
    assert!(matches!(
        archive.read_plain_stream(77, 0).unwrap_err(),
        LegacyError::Decompress { file_id: 77, .. }
    ));
}

#[test]
fn structural_slots_cross_checks_the_header_against_the_mfts_own_entry() {
    // Fails if slot 3 stops describing the region the header points at, or if
    //     the declared MFT size stops matching the entry count actually parsed
    //     out of it -- an equality, not a bound.
    let bytes = build_synthetic_archive(1, b"12345678");
    let archive = LegacyArchive::open(IoCursor::new(bytes)).unwrap();
    let s = archive.structural_slots();

    assert!(s.mft_offset_agrees);
    assert!(s.mft_size_agrees);
    assert!(s.mft_size_matches_entry_count);
    assert!(s.consistent());
    assert_eq!(s.header.unwrap().size, 32);
    assert_eq!(s.mft.unwrap().size, 5 * 24);
    // All three are stored, never compressed.
    for slot in [s.header, s.directory, s.mft] {
        assert_eq!(slot.unwrap().compression, 0);
    }
}

/// A compressed extent in the retail shape: `body`, then the 8-byte
/// `{8, 0x8001, plain}` trailer record.
fn compressed_extent(body: &[u8], plain: u32) -> RawStream {
    let mut bytes = body.to_vec();
    bytes.extend_from_slice(&PLAIN_SIZE_TRAILER_HEAD);
    bytes.extend_from_slice(&plain.to_le_bytes());
    RawStream {
        crc32: crc32(&bytes),
        bytes,
        compression: Compression::Compressed,
    }
}

/// The trailer record is not part of the compressed stream.**
///
/// Fails if the whole extent is passed: a body whose length equals the declared
/// size comes back with the trailer's 8 bytes on the end (or fails to decode),
/// instead of as the body itself. The decoder's equal-length rule copies a body
/// whose length is the declared size, which is how retail stores an
/// incompressible file.
#[test]
fn the_trailer_record_is_excluded_from_the_compressed_length() {
    let body = b"an incompressible payload";
    let raw = compressed_extent(body, u32::try_from(body.len()).unwrap());
    let out = plaintext(raw, Subject::File { file_id: 1 }).expect("the stored rule copies");
    assert_eq!(out, body);
}

/// The other half: an extent whose TOTAL length equals the
/// declared size is decoded, not copied.** This is 386729's shape.
///
/// Fails if 88 against 88 takes the "stored" branch and returns the extent
/// verbatim, still compressed. The body is 8 bytes shorter than the declared
/// size, so it reaches the decoder, which refuses bytes that are not a stream.
#[test]
fn an_extent_as_long_as_its_plaintext_is_decoded_not_copied() {
    let body: Vec<u8> = (0u8..80).map(|i| i.wrapping_mul(37) | 1).collect();
    let raw = compressed_extent(&body, 88);
    let extent = raw.bytes.clone();
    let result = plaintext(raw, Subject::File { file_id: 386_729 });
    assert!(
        !matches!(&result, Ok(out) if *out == extent),
        "the extent must not come back verbatim: {result:?}"
    );
}

/// Property tests for the trailer parser, in place of a libFuzzer target:
/// the parser is crate-private, and the fuzz binary's selector 0 cannot
/// reach it because random input never passes the extent CRC in front of
/// it. The parser is total over its input and allocates nothing, so what
/// a fuzzer would hunt (a panic, an out-of-range split) is what these
/// properties state over arbitrary bytes.
mod trailer_properties {
    use super::{PLAIN_SIZE_TRAILER_HEAD, PLAIN_SIZE_TRAILER_LEN, split_plain_size_trailer};

    quickcheck::quickcheck! {
        /// No input panics; a `Some` always splits off exactly the 8-byte
        /// record, whose head is the one the format requires.
        fn qc_split_is_total_and_exact(bytes: Vec<u8>) -> bool {
            match split_plain_size_trailer(&bytes) {
                None => true,
                Some((body, declared)) => {
                    let trailer = bytes.get(body.len()..);
                    body.len().checked_add(PLAIN_SIZE_TRAILER_LEN) == Some(bytes.len())
                        && trailer.and_then(|t| t.get(..4)) == Some(&PLAIN_SIZE_TRAILER_HEAD[..])
                        && trailer.and_then(|t| t.get(4..)) == Some(&declared.to_le_bytes()[..])
                }
            }
        }

        /// Any body with the record appended splits back into that body
        /// and that size.
        fn qc_split_round_trips(body: Vec<u8>, declared: u32) -> bool {
            let mut extent = body.clone();
            extent.extend_from_slice(&PLAIN_SIZE_TRAILER_HEAD);
            extent.extend_from_slice(&declared.to_le_bytes());
            split_plain_size_trailer(&extent) == Some((&body[..], declared))
        }
    }
}

/// An extent without the trailer record is refused rather than guessed
/// at, and a hostile declared size is still bounded before it allocates.
#[test]
fn a_missing_trailer_is_refused_and_a_huge_size_is_bounded() {
    let mut bare = b"no trailer at all".to_vec();
    bare.extend_from_slice(&17u32.to_le_bytes());
    let raw = RawStream {
        crc32: crc32(&bare),
        bytes: bare,
        compression: Compression::Compressed,
    };
    assert!(matches!(
        plaintext(raw, Subject::File { file_id: 2 }),
        Err(LegacyError::Decompress { .. })
    ));

    let raw = compressed_extent(&[0u8; 64], u32::MAX);
    assert!(matches!(
        plaintext(raw, Subject::File { file_id: 3 }),
        Err(LegacyError::PlainTooLarge { .. })
    ));
    assert!(
        split_plain_size_trailer(&[0u8; 7]).is_none(),
        "shorter than a record"
    );
}
