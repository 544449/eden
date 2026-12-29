//! The record walk: one decompressed text file in, `strings_per_file`
//! templates out.
//!
//! The file has **no header, no magic, no version, no count and no index
//! table**. The first byte of the file is the
//! first byte of record 0, and the only forward step is each record's own
//! `u16` size. The record count is not in the file: it is
//! the strings-per-file count, a parameter, which is
//! why [`TextFile::parse`] takes it rather than assuming `0x400`.
//!
//! Every read goes through [`eden_core::cursor::Cursor`], so a size field
//! that lies cannot induce an out-of-bounds read; it produces
//! [`TextTableError::RecordPastEnd`].

use eden_core::cursor::Cursor;

use crate::decode::{self, max_decoded_units};
use crate::error::TextTableError;
use crate::{MAX_BITS_PER_CHAR, STRING_HEADER_BYTES};

/// The two bytes after the last record: `[language, fileIndex]`.
///
/// The only self-describing field in the format.
///
/// **The pair is not one number:**
///
/// - **`+0` is the language id**: `0`–`10` and **`0x11`**, the twelve populated
///   rows of the file-id table. File id 13230 is `(0, 0)`, 13231 is `(1, 0)`,
///   13232 is `(0x11, 0)`, 92072–92074 are `(2, 0)`, `(3, 0)`, `(4, 0)`.
/// - **`+1` is the file's index within that language**, `0 ..= 98`.
///
/// Language 0's language byte is zero, so reading the pair as a big-endian `u16` is right for
/// English and wrong for the other eleven languages. That is why the check in
/// [`crate::TextTable::insert`] looks at [`Trailer::file_index`] only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Trailer {
    /// The language whose file set this file belongs to.
    pub language: u8,
    /// The file's own index within that language's 99 files.
    pub file_index: u8,
}

/// Where one record sits and what its header said.
///
/// Recorded during the walk so a later lookup is `O(1)`: there is no way to
/// seek to record `k` without walking `k` records, so the offset table is
/// built once.
#[derive(Clone, Copy, Debug)]
struct RecordSpan {
    /// Byte offset of the record's first header byte.
    at: usize,
    /// The record's `size` field: the whole record in bytes, header included.
    /// Validated `>= 6` and in bounds.
    size: u16,
    /// `baseChar`.
    base_char: u16,
    /// `bitsPerChar`. Validated `1 ..= 16`.
    bits_per_char: u8,
}

/// One decompressed per-language text file, walked.
///
/// Owns its bytes. The alternative — borrowing them — makes every consumer
/// carry a lifetime for the sake of one `memcpy` of ~86 KB (the mean retail
/// file), which is not a trade this crate's callers benefit from; the
/// templates it hands out are borrowed slices into that buffer, so the copy
/// happens once per file and never per string.
pub struct TextFile {
    bytes: Vec<u8>,
    records: Vec<RecordSpan>,
    trailer: Option<Trailer>,
}

impl core::fmt::Debug for TextFile {
    /// Counts, never content: a `TextFile` holds up to 227 KB of the game's
    /// text and a derived `Debug` would put all of it into any
    /// `tracing::debug!(?file)`. Same reasoning as
    /// [`eden_core::cursor::Cursor`]'s hand-written `Debug`.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextFile")
            .field("bytes", &self.bytes.len())
            .field("records", &self.records.len())
            .field("trailer", &self.trailer)
            .finish()
    }
}

impl TextFile {
    /// Walks `bytes` as exactly `strings_per_file` records.
    ///
    /// # Errors
    ///
    /// [`TextTableError::StringsPerFileZero`] and
    /// [`TextTableError::StringsPerFileTooLarge`] reject the parameter before
    /// anything is allocated. The five remaining variants reject the file:
    /// see [`TextTableError`].
    ///
    /// A file that fails at record `k` is rejected **whole**, not truncated to
    /// `k` records.
    pub fn parse(bytes: &[u8], strings_per_file: u32) -> Result<Self, TextTableError> {
        let records = scan(bytes, strings_per_file)?;
        let trailer = read_trailer(bytes, &records);
        Ok(Self {
            bytes: bytes.to_vec(),
            records,
            trailer,
        })
    }

    /// The record count a text file holds, read from the file itself: the
    /// number of well-formed records walked before exactly the two trailer
    /// bytes remain. `None` when the walk fails or ends anywhere else.
    ///
    /// The format carries no count, so this is how Eden learns the
    /// strings-per-file parameter from the archive at load rather than keeping a
    /// constant: every full file of an archive walks to the same count.
    #[must_use]
    pub fn count_records(bytes: &[u8]) -> Option<u32> {
        let mut cur = Cursor::new(bytes);
        let mut count = 0u32;
        loop {
            match bytes.len().checked_sub(cur.position())? {
                2 => return Some(count),
                0 | 1 => return None,
                _ => {}
            }
            let [size_lo, size_hi, _, _, bits_per_char, _] =
                cur.array::<STRING_HEADER_BYTES>().ok()?;
            let size = usize::from(u16::from_le_bytes([size_lo, size_hi]));
            if size < STRING_HEADER_BYTES || !(1..=MAX_BITS_PER_CHAR).contains(&bits_per_char) {
                return None;
            }
            cur.skip(size.checked_sub(STRING_HEADER_BYTES)?).ok()?;
            count = count.checked_add(1)?;
        }
    }

    /// How many records the walk produced. Equal to `strings_per_file`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the file holds no records. Only reachable for
    /// `strings_per_file == 0`, which [`TextFile::parse`] rejects, so this is
    /// always `false` — it exists because `clippy::len_without_is_empty`
    /// requires it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The two trailing bytes, or `None` if the walk did not end exactly two
    /// bytes short of the end of the file.
    ///
    /// See [`Trailer`] for what these bytes are (not one `u16`).
    #[must_use]
    pub fn trailer(&self) -> Option<Trailer> {
        self.trailer
    }

    /// The template for record `index`, or `None`.
    ///
    /// `None` has one meaning that matters and one that cannot happen. The
    /// meaning: **the string is absent** — a record of `size == 6` is a
    /// header and nothing else, and 1,485 of language 0's 101,376 ids are
    /// absent this way. That is a different outcome from an empty string, and
    /// the two are distinguishable in the file, so they are distinguishable
    /// here. The one that cannot happen: `index` out of range, i.e. `>=
    /// strings_per_file`.
    #[must_use]
    pub fn template(&self, index: u32) -> Option<Template<'_>> {
        let span = *self.records.get(usize::try_from(index).ok()?)?;
        if usize::from(span.size) <= STRING_HEADER_BYTES {
            return None;
        }
        let end = span.at.checked_add(usize::from(span.size))?;
        let record = self.bytes.get(span.at..end)?;
        Some(Template {
            record,
            base_char: span.base_char,
            bits_per_char: span.bits_per_char,
        })
    }
}

/// One localized template: **the whole record, its 6-byte header included**.
///
/// The header is part of it, so a `Template` carries everything needed to
/// decode itself.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Template<'a> {
    /// The whole record: 6-byte header followed by `size - 6` payload bytes.
    record: &'a [u8],
    base_char: u16,
    bits_per_char: u8,
}

impl core::fmt::Debug for Template<'_> {
    /// Header fields and a payload *length*, never the payload. A template is
    /// game text, and a diagnostic needs only structural numbers.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Template")
            .field("size", &self.record.len())
            .field("base_char", &self.base_char)
            .field("bits_per_char", &self.bits_per_char)
            .field("raw_utf16", &self.is_raw_utf16())
            .finish()
    }
}

impl<'a> Template<'a> {
    /// The whole record, header included.
    #[must_use]
    pub fn as_bytes(&self) -> &'a [u8] {
        self.record
    }

    /// The record's `size` field: the whole record in bytes.
    ///
    /// Always equal to `as_bytes().len()`, and always `>= 7` (a `size == 6`
    /// record is absent and never becomes a `Template`).
    #[must_use]
    pub fn size(&self) -> usize {
        self.record.len()
    }

    /// `baseChar`: the code unit that symbol `0x20` decodes to.
    #[must_use]
    pub fn base_char(&self) -> u16 {
        self.base_char
    }

    /// `bitsPerChar`, in `1 ..= 16`.
    #[must_use]
    pub fn bits_per_char(&self) -> u8 {
        self.bits_per_char
    }

    /// The payload: `size - 6` bytes.
    #[must_use]
    pub fn payload(&self) -> &'a [u8] {
        self.record.get(STRING_HEADER_BYTES..).unwrap_or(&[])
    }

    /// Whether this record takes the raw-UTF-16 path.
    ///
    /// **All three clauses are load-bearing**:
    /// three retail language-0 records have `bitsPerChar == 16` with
    /// `baseChar != 0` and must take the bit-unpack path instead.
    #[must_use]
    pub fn is_raw_utf16(&self) -> bool {
        self.base_char == 0
            && self.bits_per_char == MAX_BITS_PER_CHAR
            && self.payload().len().is_multiple_of(2)
    }

    /// Upper bound on the code units [`Template::decode`] can return.
    #[must_use]
    pub fn max_decoded_units(&self) -> usize {
        if self.is_raw_utf16() {
            self.payload().len().saturating_div(2)
        } else {
            max_decoded_units(self.payload().len(), self.bits_per_char)
        }
    }

    /// Decodes the payload to UTF-16 code units.
    ///
    /// Infallible: every condition that could make decoding go wrong —
    /// `bitsPerChar` of `0` or above `16`, a `size` below the header, a
    /// payload that runs past the end of the file — was rejected by
    /// [`TextFile::parse`], and a `Template` is only ever produced by a
    /// [`TextFile`]. There is nothing left for this to reject.
    ///
    /// **It does not decrypt.** If the record is one of the RC4-encrypted
    /// entries this returns plausible-looking noise, exactly as a correct
    /// decoder must; see [`crate`]'s *"What this crate does not do"* and
    /// [`crate::TextTable::template`].
    #[must_use]
    pub fn decode(&self) -> Vec<u16> {
        self.decode_payload(self.payload())
    }

    /// Decodes the payload for a coded
    /// string whose security field is `security`: a non-zero field RC4-
    /// decrypts the payload first (`crate::crypt`), and the plaintext then
    /// takes [`Self::decode`]'s codecs. `None` or `0` is [`Self::decode`].
    ///
    /// A wrong field (a coded string naming an id with someone else's key)
    /// decodes to noise: nothing in the record says which key is right.
    #[must_use]
    pub fn decode_secured(&self, security: Option<u64>) -> Vec<u16> {
        match security {
            Some(password) if password != 0 => {
                let plain = crate::crypt::rc4(&crate::crypt::key(password), self.payload());
                self.decode_payload(&plain)
            }
            _ => self.decode(),
        }
    }

    /// The raw-UTF-16 / bit-unpack codecs over `payload` (this record's, or
    /// its decryption: the same length, so the three-clause test reads the
    /// same).
    fn decode_payload(&self, payload: &[u8]) -> Vec<u16> {
        if self.is_raw_utf16() {
            decode::decode_raw_utf16(payload)
        } else {
            decode::unpack(payload, self.base_char, self.bits_per_char)
        }
    }
}

/// The walk itself.
fn scan(bytes: &[u8], strings_per_file: u32) -> Result<Vec<RecordSpan>, TextTableError> {
    if strings_per_file == 0 {
        return Err(TextTableError::StringsPerFileZero);
    }
    let count = usize::try_from(strings_per_file).unwrap_or(usize::MAX);

    // The one allocation sized from a caller-supplied count, bounded before it
    // is made. `bounded_count` is `eden-core`'s guard for exactly this and
    // rejects the multiplication overflowing as well as the product being
    // larger than the buffer.
    let root = Cursor::new(bytes);
    root.bounded_count(count, STRING_HEADER_BYTES)
        .map_err(|_| TextTableError::StringsPerFileTooLarge {
            strings_per_file,
            needed: count.saturating_mul(STRING_HEADER_BYTES),
            available: bytes.len(),
        })?;

    let mut cur = Cursor::new(bytes);
    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let at = cur.position();
        let record = u32::try_from(index).unwrap_or(u32::MAX);
        let header =
            cur.array::<STRING_HEADER_BYTES>()
                .map_err(|_| TextTableError::HeaderPastEnd {
                    record,
                    at,
                    available: bytes.len().saturating_sub(at),
                })?;
        // Destructured rather than indexed: no `indexing_slicing`, and the
        // field order is visible in one line.
        let [size_lo, size_hi, base_lo, base_hi, bits_per_char, _unread] = header;
        let size = u16::from_le_bytes([size_lo, size_hi]);
        let base_char = u16::from_le_bytes([base_lo, base_hi]);

        // `+0x05` is `_unread` on purpose: nothing uses it, and it is zero in
        // all 101,376 retail language-0 records.

        if usize::from(size) < STRING_HEADER_BYTES {
            return Err(TextTableError::RecordTooSmall { record, at, size });
        }
        if bits_per_char == 0 {
            return Err(TextTableError::BitsPerCharZero { record, at });
        }
        if bits_per_char > MAX_BITS_PER_CHAR {
            return Err(TextTableError::BitsPerCharTooLarge {
                record,
                at,
                bits: bits_per_char,
            });
        }

        // Exact, not saturating in effect: `size >= STRING_HEADER_BYTES` was
        // established two checks above.
        let body = usize::from(size).saturating_sub(STRING_HEADER_BYTES);
        cur.skip(body).map_err(|_| TextTableError::RecordPastEnd {
            record,
            at,
            size,
            available: bytes.len().saturating_sub(at),
        })?;

        records.push(RecordSpan {
            at,
            size,
            base_char,
            bits_per_char,
        });
    }
    Ok(records)
}

/// The two bytes after the last record, when there are exactly two.
fn read_trailer(bytes: &[u8], records: &[RecordSpan]) -> Option<Trailer> {
    let last = records.last()?;
    let end = last.at.checked_add(usize::from(last.size))?;
    let tail = bytes.get(end..)?;
    tail.first_chunk::<2>()
        .filter(|_| tail.len() == 2)
        .map(|&[language, file_index]| Trailer {
            language,
            file_index,
        })
}
