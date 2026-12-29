//! The game's per-language text tables: `id -> localized template`.
//!
//! This crate is the container between [`eden_text`] and the archive. A text
//! file is a **bare concatenation of exactly `strings_per_file` variable-length
//! string-header records** — no header, no magic, no version, no count
//! and no index table — and a string id partitions as
//! `fileIndex = id / strings_per_file`, `recordIndex = id % strings_per_file`.
//!
//! It takes `&[u8]` and names no archive. `eden-container` stops at *"here are
//! the bytes of file id N"* and this starts there; the caller composes the two.
//! The edge to [`eden_text`] points one way — [`TextTable`] implements that
//! crate's `TemplateSource` (see `catalog.rs`), so the grammar stays ignorant
//! of where templates come from.
//!
//! # Two inputs that are refused
//!
//! Both are hostile inputs reachable from a malformed archive:
//!
//! - **`bitsPerChar == 0`**, which decoding would divide by.
//! - **`size < 6`**, with which the walk would produce strings-per-file
//!   **overlapping** records: `p += size` advances by less than a header, and
//!   `size == 0` does not advance at all.
//!
//! The precedent is [`eden_text::MAX_NESTING_DEPTH`], and it is the same
//! argument: a crafted input must not turn into a crash, so Eden returns
//! [`TextTableError`], and the refusal is documented rather than silent.
//!
//! # The parser questions
//!
//! **Minimum valid input.** Two answers, because there are two doors.
//! [`TextFile::parse`] wants `strings_per_file * 6` bytes at least — with
//! `strings_per_file == 1` that is **6 bytes**, one header whose `size` is
//! `6`, which yields one *absent* string. [`TextTable::insert`] additionally
//! requires the 2-byte [`Trailer`] to be present and its `file_index` byte to
//! be the index the caller filed the payload under, so its minimum is
//! **8 bytes**. The minimum that yields one *character* is
//! 10 bytes (`size == 8`, a two-byte payload) through either door. A file of 0
//! bytes is rejected, not read as an empty table: the record count is a
//! parameter and the walk must produce exactly that many records. At the
//! retail `strings_per_file` of `0x400` the two minimums are 6,144 and
//! **6,146** bytes, and 6,146 is exactly the size of the smallest of the 99
//! retail language-0 files.
//!
//! **Maximum allocation.** Two, and the second is the one that matters.
//!
//! 1. The offset table: `strings_per_file * size_of::<RecordSpan>()`, sized
//!    from a caller parameter and bounded against the file through
//!    [`eden_core::cursor::Cursor::bounded_count`] before it is allocated —
//!    `strings_per_file` records cannot be promised by a file too small to
//!    hold their headers.
//! 2. One decoded string: **at most `(size - 6) * 8 / bitsPerChar` code
//!    units**, which at the maximum `size` of `0xFFFF` and the minimum
//!    `bitsPerChar` of `1` is **524,232 `u16` — 1,048,464 bytes, a 16x
//!    expansion out of a single 64 KiB record**. That bound is *reachable*:
//!    at one bit per symbol, symbol `1` is the character `0`, so a payload of
//!    `0xFF` bytes decodes to half a million `'0'`s.
//!
//!    **This is the derived bound, not the retail maximum, and the distinction
//!    is why it is written this way.** The retail worst case is a 3,456-byte
//!    record decoding to 1,725 code units; a bound quoting the on-disk figure
//!    instead of the decoded one is wrong by 4x.
//!
//! A whole file is bounded by the same relation: the payloads of its records
//! sum to less than its length, so decoding every record of an `n`-byte file
//! yields fewer than `8n` code units.
//!
//! **Truncation, unknown version, invalid offset.** There is **no version
//! field** — the format has no header at all, so there is no unknown-version
//! case and nothing to guess. There are **no offsets**: the file is a pure
//! forward walk with no back-references, so there is no invalid-offset case
//! either; the only file-derived quantity is each record's own `size`, and it
//! is validated against the bytes remaining before the cursor is advanced.
//! Truncation at any point — a header that will not fit, a body that will not
//! fit — is a typed error naming the record index and the byte offset, and the
//! **whole file is rejected rather than truncated to the records that did
//! parse**.
//!
//! # What holds for which language
//!
//! **All twelve languages:** every text file in the retail archive walks as
//! exactly 1024 records — 2,364 payloads carrying a complete **12 x 99** grid
//! of `[language, fileIndex]` trailers, the twelve language bytes being exactly
//! the file-id table's twelve non-NULL rows (`src/real_text_tables.rs`).
//!
//! **Language 0 only:** the decoded content — the `bitsPerChar` counts, the
//! absent count, both codecs producing the expected text. 99 files, 101,376
//! records, 0 failures. Language 0 is English.
//!
//! **What the other eleven languages' records decode to is not checked.**
//! Assumed: the language names beyond 0; Korean (language 1) is the
//! likeliest place for a surprise. The walk holding for a file says nothing
//! about whether its `baseChar` alphabet decodes to the right characters.
//!
//! **This crate owns no language and no current-language state.** See
//! [`TextTable`].
//!
//! # What this crate does not do
//!
//! **It does not decrypt on its own.** A record whose *coded string* carried a
//! non-zero 64-bit security field is RC4 ciphertext; the key travels inside
//! the coded string, not in the archive, so it is not available to a
//! `&[u8]`-in parser. See
//! [`TextTable::template`], which says what a caller may and may not conclude
//! from a `Some`. A caller holding the field passes it:
//! [`TextTable::template_secured`] / [`Template::decode_secured`] run the
//! RC4 key derivation and RC4 (`crypt`).
//!
//! The 32 entries of [`CHAR_TABLE`] are fixed. Source: cross-checked against `Py4GW Reforged`
//! `string_table.py` (nothing taken).

mod catalog;
mod crypt;
mod decode;
mod error;
mod table;

#[cfg(test)]
mod real_text_tables;
#[cfg(test)]
mod tests;

pub use catalog::{Lookup, TextTable};
pub use decode::CHAR_TABLE;
pub use error::TextTableError;
pub use table::{Template, TextFile, Trailer};

/// The string header's size: `u16 size`, `u16 baseChar`, `u8
/// bitsPerChar`, and one unused byte.
pub const STRING_HEADER_BYTES: usize = 6;

/// The largest accepted `bitsPerChar`.
pub const MAX_BITS_PER_CHAR: u8 = 16;
