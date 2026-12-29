//! The record walk and both codecs against the **real retail archive** —
//! every text file in the archive, not just English.
//!
//! # It writes down no file ids, and that is deliberate
//!
//! Only **two** of the file-id table's 99 values are written down: ninety-nine
//! ids in a test file would be an extracted table. So this test **discovers**
//! the text files: every payload in the archive that walks as exactly
//! strings-per-file string records and ends two bytes short is a text
//! file, and the two bytes say which one.
//!
//! The archive holds **two byte-identical copies of nearly every text file**
//! under different file ids (1,176 of the 1,188 language/index pairs; only
//! index 98 is single). Nothing in a payload says which copy the game uses;
//! the shipped path takes the ids from the file-id table.
//!
//! # What this proves, and what would be circular
//!
//! Files are *selected* by "walks as 1024 records", so asserting that they
//! walk would be vacuous. The claim with content is that the discovered set is
//! **a complete 12 x N grid**: twelve language ids, each with file
//! indices `0 ..= N - 1` and no holes, N the archive's own row width (99 in
//! an older archive, 101 in a later one, never below 99).
//! A walk that were subtly wrong would fail
//! to walk some files, they would drop out of the set, and the grid would have
//! gaps. The language bytes found in the archive must also be the twelve
//! populated languages of the file-id table.
//!
//! It is also anchored to the file-id table at the two values written here,
//! `13230` and `185424`, which must turn up in the discovered set as language
//! 0's files `0` and `1`. That is the check that discovery found the table's
//! files, and not merely 1,188 files shaped like them.
//!
//! # Why the bit-packed majority is checked structurally and not by decoding
//!
//! **Retail holds no bit-packed plaintext, in any language, so there is nothing
//! to decode it against.** Every bit-packed record is RC4-encrypted, the
//! bitmask is indexed by string id **alone**, not by `(language, id)`, and the
//! key rides in the *coded string*, not in the archive, so a `&[u8]`-in parser
//! cannot have it.
//!
//! The content check for that path is the differential vector in
//! `src/tests.rs`, whose bytes come from a separate implementation of the
//! reservoir; what the archive can check is structure, which is
//! `units_in_range == bit_packed` below.
//!
//! # No payload is committed
//!
//! Everything asserted is a count, a structural property, or a short string.
//!
//! # Running it
//!
//! ```text
//! cargo test -p eden-locale --lib real_text_tables:: -- --ignored --nocapture
//! ```
//!
//! Takes about two minutes: it decompresses every archive payload in the size
//! range a text file could occupy. `#[ignore]`d because it needs the 4.2 GB
//! retail archive, which is not in the repo and not on CI.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use crate::{CHAR_TABLE, TextFile, TextTable, Trailer};
use eden_container::legacy::{Compression, LegacyArchive};
use eden_core::SourceKey;

/// Set to `1` to turn a skipped retail run into a failure.
///
/// Without it, a machine without the archive takes the skip
/// branch, prints, and returns `Ok` -- so **the run reads as a pass having
/// examined nothing**. Same variable, same wording and same shape as
/// `eden-assets/tests/real_environment_chunk.rs`.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// The smallest payload the sweep looks at: one absent record and the
/// trailer. Low on purpose, so a text file at any record count is seen.
const MIN_PLAIN: u32 = 6 + 2;

/// A generous ceiling on a text file. The largest real one is 227,908 bytes;
/// this only decides how much of the archive is decompressed, and anything
/// above it could not be walked as 1024 records anyway.
const MAX_PLAIN: u32 = 400_000;

/// The twelve populated languages of the file-id table: `0`–`10` and `0x11`.
const POPULATED_LANGUAGES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0x11];

/// The only two file-id table values written here: row 0 index 0 is file
/// id **13230** and row 0 index 1 is **185424**. The other 97 are deliberately
/// not written down — which is why this test discovers the files rather than
/// listing them.
///
/// They are used as an **anchor**, not as an index: they tie the discovered
/// set to the file-id table at two points.
const ANCHOR_FILE_IDS: [(u32, u8); 2] = [(13_230, 0), (185_424, 1)];

/// String id `0x4EA` is network error code 5's message,
/// at file index 1 record 234, `baseChar == 0, bitsPerChar == 0x10` — raw
/// UTF-16, like every other pregame id.
const ENET_ERROR_5: u32 = 0x4EA;

/// A prefix of [`ENET_ERROR_5`]'s message.
const ENET_ERROR_5_PREFIX: &str =
    "Guild Wars was unable to connect to the game server due to a network error.";

/// Id 8 is the identity template.
const IDENTITY_TEMPLATE: u32 = 0x008;

/// The two `[language, fileIndex]` bytes every text file ends with.
const TRAILER_BYTES: usize = 2;

/// An absent record is its six-byte header and nothing else: `scan` rejects
/// `size < 6` and `TextFile::template` returns `None` at `size == 6`, so the
/// span is exactly this wide.
const ABSENT_RECORD_BYTES: usize = 6;

/// What the sweep found. Every field is a count; none is content.
#[derive(Default)]
struct Counts {
    archive_entries: usize,
    /// Payloads in the size range a text file could occupy.
    candidates: usize,
    /// Of those, the ones that walked as strings-per-file records.
    text_files: usize,
    /// `(language, file_index)` -> how many copies carry it.
    copies: BTreeMap<(u8, u8), usize>,
    /// Payloads that walk to a trailer naming a populated language at a
    /// record count other than the anchor file's: `count -> how many`.
    other_lengths: BTreeMap<u32, usize>,
    /// Language 0 only, from here down.
    records: usize,
    absent: usize,
    raw_utf16: usize,
    bit_packed: usize,
    bits_per_char: BTreeMap<u8, usize>,
    /// The record header's last byte (`+0x05`), which nothing reads.
    unread_byte: BTreeMap<u8, usize>,
    largest_record: usize,
    longest_decode: usize,
    plaintext_bytes: usize,
    /// Bytes accounted for by the record walk: the sum of `Template::size()`
    /// over present records. Absent records are exactly
    /// `ABSENT_RECORD_BYTES` each and are counted in [`Counts::absent`]
    /// instead, because they never become a `Template`.
    ///
    /// Exists so [`Counts::plaintext_bytes`] can be checked against the walk
    /// that produced it rather than against a total measured on one archive.
    record_bytes: usize,
    /// Bit-packed records whose decoded units all fall inside [`CHAR_TABLE`]
    /// or the record's own `baseChar` alphabet.
    units_in_range: usize,
    /// Bit-packed records that decode to something that looks like English.
    /// See the assertion for why this is expected to be zero.
    english_looking: usize,
    /// Duplicate language-0 copies compared byte for byte.
    duplicate_pairs_compared: usize,
    /// The trailer each [`ANCHOR_FILE_IDS`] anchor id turned out to carry.
    anchors: BTreeMap<u32, Trailer>,
}

impl core::fmt::Debug for Counts {
    /// Hand-written for one reason: `copies` has 1,188 entries and a derived
    /// `Debug` prints every one of them, burying the twenty numbers a reader
    /// came for. It is summarised into the two facts that matter -- how many
    /// distinct `(language, file_index)` pairs exist, and how many copies of
    /// each the archive keeps.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut per_pair: BTreeMap<usize, usize> = BTreeMap::new();
        for count in self.copies.values() {
            let slot = per_pair.entry(*count).or_default();
            *slot = slot.saturating_add(1);
        }
        f.debug_struct("Counts")
            .field("archive_entries", &self.archive_entries)
            .field("candidates", &self.candidates)
            .field("text_files", &self.text_files)
            .field("distinct_language_file_pairs", &self.copies.len())
            .field("pairs_by_copy_count", &per_pair)
            .field("records", &self.records)
            .field("absent", &self.absent)
            .field("raw_utf16", &self.raw_utf16)
            .field("bit_packed", &self.bit_packed)
            .field("bits_per_char", &self.bits_per_char)
            .field("unread_byte", &self.unread_byte)
            .field("largest_record", &self.largest_record)
            .field("longest_decode", &self.longest_decode)
            .field("plaintext_bytes", &self.plaintext_bytes)
            .field("record_bytes", &self.record_bytes)
            .field("units_in_range", &self.units_in_range)
            .field("english_looking", &self.english_looking)
            .field("duplicate_pairs_compared", &self.duplicate_pairs_compared)
            .field("anchors", &self.anchors)
            .finish_non_exhaustive()
    }
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script — open, sweep, count,
// assert — and splitting it would thread the counts through five helpers to
// satisfy a line count, making the order of the steps harder to see. Same
// treatment as `crates/eden-container/tests/real_map_extraction.rs`.
#[expect(
    clippy::too_many_lines,
    reason = "a linear script; see the comment above"
)]
fn every_text_file_in_the_retail_archive_walks_and_language_0_counts_as_documented() {
    let Some(mut archive) = open_archive() else {
        return;
    };
    let mut counts = Counts::default();

    // Collected first: `directory_records` borrows the archive and `read_raw`
    // needs it mutably. Each record is read at the stream index of **its own**
    // head MFT entry, not `archive_stream1`.
    let entries: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    counts.archive_entries = entries.len();

    // The strings-per-file count is read, not assumed: the record count the
    // first anchor file walks to. Every other text file must walk to it too.
    let (anchor_id, _) = ANCHOR_FILE_IDS[0];
    let anchor_stream = entries
        .iter()
        .find(|&&(id, _)| id == anchor_id)
        .map(|&(_, stream)| stream)
        .expect("the anchor file id is in the archive");
    let strings_per_file = plaintext(&mut archive, anchor_id, anchor_stream)
        .and_then(|plain| TextFile::count_records(&plain))
        .expect("the anchor file walks to a trailer");
    println!("strings per file (anchor's count): {strings_per_file}");

    // Only language 0's payloads are kept; the rest are counted and dropped,
    // which keeps this test inside ~20 MB instead of ~200.
    let mut language_0: BTreeMap<u8, Vec<u8>> = BTreeMap::new();

    for (file_id, stream) in entries {
        let Some(plain) = plaintext(&mut archive, file_id, stream) else {
            continue;
        };
        counts.candidates = counts.candidates.saturating_add(1);

        let Some(count) = TextFile::count_records(&plain).filter(|&n| n > 0) else {
            continue;
        };
        let Ok(file) = TextFile::parse(&plain, count) else {
            continue;
        };
        let Some(trailer) = file.trailer() else {
            continue;
        };
        if count != strings_per_file {
            if POPULATED_LANGUAGES.contains(&trailer.language) {
                *counts.other_lengths.entry(count).or_default() += 1;
            }
            continue;
        }
        counts.text_files = counts.text_files.saturating_add(1);
        let slot = counts
            .copies
            .entry((trailer.language, trailer.file_index))
            .or_default();
        *slot = slot.saturating_add(1);
        if ANCHOR_FILE_IDS.iter().any(|&(id, _)| id == file_id) {
            counts.anchors.insert(file_id, trailer);
        }

        if trailer.language == 0 {
            match language_0.entry(trailer.file_index) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(plain);
                }
                std::collections::btree_map::Entry::Occupied(held) => {
                    // The archive keeps two copies of nearly every text file.
                    // They are byte-identical, which is what makes taking
                    // either one for the counts below unambiguous.
                    assert_eq!(
                        held.get(),
                        &plain,
                        "language 0 file {} has two copies that differ",
                        trailer.file_index
                    );
                    counts.duplicate_pairs_compared =
                        counts.duplicate_pairs_compared.saturating_add(1);
                }
            }
        }
    }

    // ---- one count: every text file walks to the anchor's ------------------
    assert!(
        counts.other_lengths.is_empty(),
        "text files at a record count other than {strings_per_file}: {:?}",
        counts.other_lengths
    );

    // ---- the grid: the claim discovery does NOT make circular -------------
    let languages: BTreeSet<u8> = counts.copies.keys().map(|&(lang, _)| lang).collect();
    assert_eq!(
        languages,
        POPULATED_LANGUAGES.into_iter().collect::<BTreeSet<_>>(),
        "the archive's language bytes must be exactly the file-id table's 12 non-NULL rows"
    );
    // The row width differs between client builds, so it is read from the
    // archive: the highest file index any language carries, plus one. Every
    // language must then hold every index below it: a file that failed to walk
    // is a hole.
    let files_per_language = counts
        .copies
        .keys()
        .map(|&(_, index)| u32::from(index) + 1)
        .max()
        .unwrap_or(0);
    assert!(files_per_language > 0, "the archive holds no text files");
    for language in POPULATED_LANGUAGES {
        let indices: BTreeSet<u8> = counts
            .copies
            .keys()
            .filter(|&&(lang, _)| lang == language)
            .map(|&(_, index)| index)
            .collect();
        let expected: BTreeSet<u8> = (0..files_per_language)
            .map(|n| u8::try_from(n).expect("a u8 file index plus one, less one"))
            .collect();
        assert_eq!(
            indices,
            expected,
            "language {language} must cover file indices 0..={} with no holes",
            files_per_language - 1
        );
    }
    assert_eq!(counts.copies.len(), 12 * files_per_language as usize);
    println!("text files per language: {files_per_language}");

    // The anchor: the sweep found the same files the file-id table names, at the two
    // ids written here. Without this the grid could in principle
    // be 1,188 files that merely look like text tables.
    for (file_id, file_index) in ANCHOR_FILE_IDS {
        assert_eq!(
            counts.anchors.get(&file_id),
            Some(&Trailer {
                language: 0,
                file_index
            }),
            "file-id row 0 index {file_index} is file id {file_id}; \
             the sweep must have found it as language 0 file {file_index}"
        );
    }

    // ---- language 0, record by record -------------------------------------
    let mut table = TextTable::new(strings_per_file, files_per_language)
        .expect("both retail parameters are non-zero");
    for (index, bytes) in &language_0 {
        counts.plaintext_bytes = counts.plaintext_bytes.saturating_add(bytes.len());
        // `insert` re-walks AND checks the trailer's file index against the
        // index the file was filed under, which is the free validation
        // of `strings_per_file`.
        table
            .insert(u32::from(*index), bytes)
            .unwrap_or_else(|e| panic!("language 0 file {index}: {e}"));
    }
    assert_eq!(table.len(), files_per_language as usize);

    for index in language_0.keys() {
        let file = table.file(u32::from(*index)).expect("just inserted");
        assert_eq!(file.len(), strings_per_file as usize);
        for record in 0..strings_per_file {
            counts.records = counts.records.saturating_add(1);
            let Some(template) = file.template(record) else {
                counts.absent = counts.absent.saturating_add(1);
                continue;
            };
            *counts
                .bits_per_char
                .entry(template.bits_per_char())
                .or_default() += 1;
            *counts
                .unread_byte
                .entry(template.as_bytes().get(5).copied().unwrap_or(0xFF))
                .or_default() += 1;
            counts.largest_record = counts.largest_record.max(template.size());
            counts.record_bytes = counts.record_bytes.saturating_add(template.size());

            let decoded = template.decode();
            assert!(
                decoded.len() <= template.max_decoded_units(),
                "file {index} record {record}: decoded {} units, bound is {}",
                decoded.len(),
                template.max_decoded_units()
            );
            counts.longest_decode = counts.longest_decode.max(decoded.len());

            if template.is_raw_utf16() {
                counts.raw_utf16 = counts.raw_utf16.saturating_add(1);
                continue;
            }
            counts.bit_packed = counts.bit_packed.saturating_add(1);
            if decoded.iter().all(|&unit| {
                in_char_table(unit)
                    || in_alphabet(unit, template.base_char(), template.bits_per_char())
            }) {
                counts.units_in_range = counts.units_in_range.saturating_add(1);
            }
            if looks_like_english(&decoded) {
                counts.english_looking = counts.english_looking.saturating_add(1);
            }
        }
    }

    println!("--- retail Gw.dat -> eden-locale ---");
    println!("{counts:#?}");

    // ---- what is asserted, and what is only printed ----------------------
    //
    // `plaintext_bytes`, `absent`, `raw_utf16` and the `bits_per_char`
    // histogram differ between archives.
    //
    //                        **They are properties of the PATCH, not of the
    //   format**: they are in the `Counts` dump above and asserted only through
    //   the relations they must satisfy on every archive.
    //
    // Everything below IS invariant, or is content and marked as such so a
    // future disagreement is legible rather than surprising.
    assert_eq!(
        counts.records,
        files_per_language as usize * strings_per_file as usize,
        "files x strings-per-file ids is the id space per language, a format property"
    );

    // 1. The record walk tiles the file exactly: no gap, no overlap.
    //
    // `scan` rejects `size < 6`; `template()` returns `None` at `size == 6`, so
    // an absent record is exactly six bytes; `trailer()` is `Some` only when
    // the walk ended two bytes short of the end, which every file here
    // satisfies because the sweep filtered on it. So the accounted bytes must
    // equal the decompressed bytes. A walk that slid, double-counted a span or
    // dropped one breaks this; a content patch cannot.
    let files = files_per_language as usize;
    let accounted = counts
        .record_bytes
        .saturating_add(counts.absent.saturating_mul(ABSENT_RECORD_BYTES))
        .saturating_add(TRAILER_BYTES.saturating_mul(files));
    assert_eq!(
        accounted, counts.plaintext_bytes,
        "the walk must account for every decompressed byte: {} record bytes + {} \
         absent x {ABSENT_RECORD_BYTES} + {files} files x {TRAILER_BYTES} trailer \
         != {} decompressed",
        counts.record_bytes, counts.absent, counts.plaintext_bytes
    );

    // 2. A floor, because the identity above holds vacuously over an empty
    //    sweep. An all-absent file is `count * 6 + 2` bytes; retail is ~14x
    //    that. This fails a decoder that lost most of its payload without
    //    pinning a patch level.
    let all_absent_file = (strings_per_file as usize)
        .saturating_mul(6)
        .saturating_add(2);
    let all_absent = all_absent_file.saturating_mul(files);
    assert!(
        counts.plaintext_bytes > all_absent.saturating_mul(4),
        "language 0 decompressed to {} bytes; an all-absent language would be {}, \
         so this is a truncated sweep rather than retail data",
        counts.plaintext_bytes,
        all_absent
    );

    // 3. The partition. Every record is absent, raw UTF-16, or bit-packed, and
    //    the three counts are taken on different branches, so a record double
    //    counted or dropped shows up here.
    assert_eq!(
        counts
            .bit_packed
            .saturating_add(counts.raw_utf16)
            .saturating_add(counts.absent),
        counts.records,
        "absent + raw-UTF-16 + bit-packed must partition the id space"
    );

    // 4. The three-clause exception, as a relation rather than as two totals.
    //    The raw-UTF-16 path is taken only for `baseChar == 0 &&
    //    bitsPerChar == 0x10 && !(payloadLen & 1)`, and there are exactly 3
    //    language-0 records with `bitsPerChar == 16` and `baseChar != 0` that
    //    therefore bit-unpack instead. A decode that dropped a clause drives this
    //    to 0.
    assert_eq!(
        counts
            .bits_per_char
            .get(&16)
            .copied()
            .unwrap_or_default()
            .saturating_sub(counts.raw_utf16),
        3,
        "3 records carry bitsPerChar 16 with baseChar != 0 and fail the \
         three-clause raw-UTF-16 test"
    );

    // 5. Every present record contributed exactly one histogram entry.
    assert_eq!(
        counts.bits_per_char.values().copied().sum::<usize>(),
        counts.records - counts.absent,
        "the bitsPerChar histogram covers the present records and nothing else"
    );

    // 6. The rare alphabets. Content-derived, but identical across archives,
    //    which is what makes them worth pinning: they are the exotic buckets,
    //    and a decode that misread `bitsPerChar` would move them long before it
    //    moved 6 or 7.
    for (bits, expected) in [(5u8, 879usize), (8, 16), (13, 4), (14, 2)] {
        assert_eq!(
            counts.bits_per_char.get(&bits).copied().unwrap_or_default(),
            expected,
            "the bitsPerChar {bits} bucket"
        );
    }

    // 7. Content-derived, and kept exact deliberately: a new value is worth a
    //    stop rather than a silent drift. Each known value is listed.
    assert!(
        [3_456, 5_292].contains(&counts.largest_record),
        "the largest record is 3,456 bytes in older archives and 5,292 in \
         later ones; got {}",
        counts.largest_record
    );

    assert_eq!(
        counts.unread_byte,
        BTreeMap::from([(0u8, counts.records - counts.absent)]),
        "+0x05 is zero in every record"
    );

    // ---- acceptance vector 1 of 2: the raw-UTF-16 path --------------------
    let record = table.record(ENET_ERROR_5).expect("0x4EA is present");
    assert!(record.is_raw_utf16());
    assert_eq!(record.base_char(), 0);
    assert_eq!(record.bits_per_char(), 16);
    let enet5 =
        String::from_utf16(&table.template(ENET_ERROR_5).expect("present")).expect("valid UTF-16");
    assert!(
        enet5.starts_with(ENET_ERROR_5_PREFIX),
        "0x4EA decoded to {} chars beginning {:?}",
        enet5.chars().count(),
        enet5.chars().take(40).collect::<String>()
    );

    // Id 8 is the identity template — the check that the id partition
    // landed in the right FILE as well as the right record.
    let identity = table.template(IDENTITY_TEMPLATE).expect("id 8 is present");
    assert_eq!(
        String::from_utf16(&identity).expect("valid UTF-16"),
        "%str1%"
    );

    // ---- acceptance vector 2 of 2: the bit-packed majority ----------------
    // On real bytes only the structure can be checked, and the second
    // assertion is why. The content check for this path is the differential
    // vector in `src/tests.rs`.
    // A proportion, not an exact count: the bit-packed total moves with every
    // patch. The exact count adds nothing the partition assertion above does
    // not already tie down; the proportion is what "the bit-packed majority"
    // means and it fails a decode that sends the majority path down the
    // raw-UTF-16 branch or vice versa.
    let bit_packed_pct = counts
        .bit_packed
        .saturating_mul(100)
        .checked_div(counts.records)
        .unwrap_or_default();
    assert!(
        (70..=75).contains(&bit_packed_pct),
        "the bit-packed majority is 72% of the records; this run says {bit_packed_pct}% \
         from {} of {} records",
        counts.bit_packed,
        counts.records
    );
    assert_eq!(
        counts.units_in_range, counts.bit_packed,
        "every decoded unit is either a CHAR_TABLE entry or inside the record's own \
         baseChar alphabet -- the property that fails if the symbol mapping is wrong"
    );
    assert_eq!(
        counts.english_looking, 0,
        "EVERY bit-packed record in retail language 0 is RC4 ciphertext, and this crate \
         does not decrypt: the key travels in the coded string, not in the archive. A \
         non-zero count here means either the corpus changed or decryption landed, and \
         either way the comment above this line is now wrong."
    );
}

/// Opens the retail archive, or prints why it is skipping and returns `None`.
fn open_archive() -> Option<LegacyArchive<File>> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    if !path.exists() {
        announce_skip(&format!(
            "{} not present -- set EDEN_GAME_DAT to an archive on this machine",
            path.display()
        ));
        return None;
    }
    // The game holds the archive exclusively while it runs, so this fails then
    // rather than reading torn bytes.
    let file = File::open(&path).expect("open Gw.dat");
    Some(LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory"))
}

/// One archive stream decompressed, or `None` if it cannot be a text file.
///
/// The size filter is what makes this test two minutes rather than twenty: the
/// uncompressed length of a compressed extent is its own trailing `u32`, so
/// most of the archive is rejected without being decompressed at all.
fn plaintext(archive: &mut LegacyArchive<File>, file_id: u32, stream: u16) -> Option<Vec<u8>> {
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    match raw.compression {
        Compression::Stored => {
            let len = u32::try_from(raw.bytes.len()).ok()?;
            (MIN_PLAIN..=MAX_PLAIN).contains(&len).then_some(raw.bytes)
        }
        Compression::Compressed => {
            // The trailer record is not compressed data.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if !(MIN_PLAIN..=MAX_PLAIN).contains(&len) {
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).ok()?];
            eden_compress::decompress_into(body, &mut out, None).ok()?;
            Some(out)
        }
    }
}

fn in_char_table(unit: u16) -> bool {
    CHAR_TABLE.contains(&unit)
}

/// Whether `unit` could have come from a symbol of `0x20 ..= (1 << bits) - 1`
/// mapped through `base_char - 0x20 + symbol`.
///
/// The formula is **inverted** here — `symbol = unit - base_char + 0x20` —
/// rather than by calling anything in `eden-locale`. That is what makes it a
/// check on the decoder instead of a restatement of it. Wrapping, because the
/// decoder's 16-bit arithmetic wraps.
fn in_alphabet(unit: u16, base_char: u16, bits_per_char: u8) -> bool {
    let symbols = 1u32.wrapping_shl(u32::from(bits_per_char));
    let symbol = unit.wrapping_sub(base_char).wrapping_add(0x20);
    symbol >= 0x20 && u32::from(symbol) < symbols
}

/// A crude English test: enough letters and enough spaces.
///
/// RC4 ciphertext unpacked at 7 bits is uniform over 128 symbols, so it hits a
/// space roughly one time in 128 where English hits one in six.
fn looks_like_english(units: &[u16]) -> bool {
    if units.len() < 20 {
        return false;
    }
    let spaces = units.iter().filter(|&&u| u == u16::from(b' ')).count();
    let lettery = units
        .iter()
        .filter(|&&u| {
            u == u16::from(b' ') || char::from_u32(u32::from(u)).is_some_and(char::is_alphabetic)
        })
        .count();
    spaces.saturating_mul(12) > units.len()
        && lettery.saturating_mul(20) > units.len().saturating_mul(17)
}

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
///
/// The wording is `eden-render`'s: a bare `skipping:` reads as a pass in a
/// scrolling log and `SKIPPED -- NOT A PASS` does not.
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}
