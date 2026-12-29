//! Unit tests and the two acceptance vectors.
//!
//! # Why there are two vectors and not one
//!
//! String id `0x4EA` — and **every other pregame id** — is `baseChar == 0,
//! bitsPerChar == 0x10`: raw UTF-16. An implementation with only that path
//! passes it while being wrong for 72% of the records, so a second vector from
//! the bit-packed majority is mandatory.
//!
//! # Where the bit-packed vector's bytes come from, and why not from retail
//!
//! **Retail language 0 cannot supply one**: every bit-packed record is
//! RC4-encrypted and the encryption bitmask is indexed by string id alone, not
//! by `(language, id)`, so the archive holds no bit-packed plaintext in any
//! language.
//!
//! So [`bit_packed_vector_decodes_through_the_char_table_and_the_alphabet`]
//! carries bytes produced by a **separate Python implementation** of the
//! reservoir, not by any code in this crate. If this crate's bit order, symbol
//! width, character table or `baseChar` arithmetic is wrong, the assertion
//! fails. The retail bit-packed records are still exercised, for their
//! structural invariants, by `src/real_text_tables.rs`.

use crate::{
    CHAR_TABLE, Lookup, MAX_BITS_PER_CHAR, STRING_HEADER_BYTES, Template, TextFile, TextTable,
    TextTableError, Trailer,
};

/// One record, as it appears on disk.
struct Rec {
    base_char: u16,
    bits_per_char: u8,
    payload: Vec<u8>,
}

impl Rec {
    fn new(base_char: u16, bits_per_char: u8, payload: &[u8]) -> Self {
        Self {
            base_char,
            bits_per_char,
            payload: payload.to_vec(),
        }
    }

    /// An absent string: a header and nothing else.
    fn absent() -> Self {
        Self::new(0, MAX_BITS_PER_CHAR, &[])
    }

    /// Raw UTF-16: `baseChar == 0`, `bitsPerChar == 0x10`, even payload.
    fn utf16(text: &str) -> Self {
        let mut payload = Vec::new();
        for unit in text.encode_utf16() {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
        Self::new(0, MAX_BITS_PER_CHAR, &payload)
    }

    fn bytes(&self) -> Vec<u8> {
        let size = u16::try_from(STRING_HEADER_BYTES.saturating_add(self.payload.len()))
            .expect("record fits");
        let mut out = Vec::with_capacity(usize::from(size));
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&self.base_char.to_le_bytes());
        out.push(self.bits_per_char);
        out.push(0); // `+0x05`, zero in all 101,376 retail records
        out.extend_from_slice(&self.payload);
        out
    }
}

/// A whole text file in language 0: the records back to back, then the
/// 2-byte `[language, fileIndex]` trailer.
fn file_bytes(records: &[Rec], file_index: u8) -> Vec<u8> {
    language_file_bytes(records, 0, file_index)
}

/// The same, for a language other than English. Kept separate because almost
/// every test here is language-agnostic and passing `0` at every call site
/// would say otherwise.
fn language_file_bytes(records: &[Rec], language: u8, file_index: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for rec in records {
        out.extend_from_slice(&rec.bytes());
    }
    out.extend_from_slice(&[language, file_index]);
    out
}

fn text(units: &[u16]) -> String {
    String::from_utf16(units).expect("decoded units are valid UTF-16")
}

// ---------------------------------------------------------------------------
// The two hostile inputs that are refused. First tests, not an afterthought:
// both are reachable from a malformed archive.

#[test]
fn a_record_the_walk_cannot_step_over_or_decode_is_refused_where_it_sits() {
    use TextTableError::{BitsPerCharTooLarge, BitsPerCharZero, RecordTooSmall};
    // Hand-built where `Rec` cannot express a size that disagrees with its
    // payload.
    let cases: [(&str, Vec<u8>, u32, TextTableError); 5] = [
        (
            // Decoding this record would divide by zero.
            "bits per char zero",
            file_bytes(&[Rec::new(0x41, 0, &[0xFF, 0xFF])], 0),
            1,
            BitsPerCharZero { record: 0, at: 0 },
        ),
        (
            // `size == 0` never advances the cursor, so every record would
            // read the same six bytes.
            "size zero",
            vec![0x00, 0x00, 0x41, 0x00, 0x07, 0x00, 0x00, 0x00],
            1,
            RecordTooSmall {
                record: 0,
                at: 0,
                size: 0,
            },
        ),
        (
            // `size == 5` advances by less than a header, so record 1 starts
            // inside record 0.
            "size below the header",
            vec![0x05, 0x00, 0x41, 0x00, 0x07, 0x00, 0x00, 0x00],
            1,
            RecordTooSmall {
                record: 0,
                at: 0,
                size: 5,
            },
        ),
        (
            // Not record 0: the diagnostic has to survive a walk that got
            // somewhere.
            "a later record",
            file_bytes(
                &[
                    Rec::utf16("ok"),
                    Rec::utf16("also ok"),
                    Rec::new(0x41, 0, &[0xFF]),
                ],
                0,
            ),
            3,
            BitsPerCharZero {
                record: 2,
                at: 10 + 20,
            },
        ),
        (
            "bits per char above sixteen",
            file_bytes(&[Rec::new(0x41, 17, &[0xFF, 0xFF])], 0),
            1,
            BitsPerCharTooLarge {
                record: 0,
                at: 0,
                bits: 17,
            },
        ),
    ];
    for (name, bytes, count, expected) in cases {
        let err = TextFile::parse(&bytes, count).unwrap_err();
        assert_eq!(err, expected, "{name}");
    }
}

#[test]
fn a_header_that_does_not_fit_is_truncation_not_a_short_file() {
    // Two records in 20 bytes, so the up-front `strings_per_file * 6` guard
    // passes; record 0 then eats 18 of them and record 1's header will not
    // fit.
    let mut bytes = Rec::utf16("abcdef").bytes();
    assert_eq!(bytes.len(), 18);
    bytes.extend_from_slice(&[0x08, 0x00]);
    let err = TextFile::parse(&bytes, 2).unwrap_err();
    assert_eq!(
        err,
        TextTableError::HeaderPastEnd {
            record: 1,
            at: 18,
            available: 2
        }
    );
}

/// The strings-per-file count of the synthetic files below. Arbitrary: the
/// count is read from a file, never assumed.
const SYNTHETIC_SPF: u32 = 40;

#[test]
fn the_record_count_is_read_from_the_file() {
    let records: Vec<Rec> = (0..SYNTHETIC_SPF)
        .map(|i| {
            if i % 3 == 0 {
                Rec::utf16("ab")
            } else {
                Rec::absent()
            }
        })
        .collect();
    let bytes = file_bytes(&records, 4);
    assert_eq!(TextFile::count_records(&bytes), Some(SYNTHETIC_SPF));
    assert_eq!(TextFile::count_records(&[7, 0]), Some(0), "only a trailer");
    // No trailer, a torn record, a lying size, a zero width: no count.
    assert_eq!(TextFile::count_records(&bytes[..bytes.len() - 2]), None);
    assert_eq!(TextFile::count_records(&bytes[..bytes.len() - 3]), None);
    assert_eq!(TextFile::count_records(&[]), None);
    let mut bad = bytes.clone();
    bad[0] = 5;
    assert_eq!(TextFile::count_records(&bad), None);
    let mut bad = bytes;
    bad[4] = 0;
    assert_eq!(TextFile::count_records(&bad), None);
}

#[test]
fn the_smallest_valid_file_is_its_headers_plus_the_trailer() {
    // The module docs' "minimum valid input": `count * 6 + 2` bytes, every
    // record absent.
    let records: Vec<Rec> = (0..SYNTHETIC_SPF).map(|_| Rec::absent()).collect();
    let bytes = file_bytes(&records, 0);
    assert_eq!(bytes.len(), 40 * 6 + 2);

    let file = TextFile::parse(&bytes, SYNTHETIC_SPF).unwrap();
    assert_eq!(file.len(), 40);
    assert_eq!(
        file.trailer(),
        Some(Trailer {
            language: 0,
            file_index: 0
        })
    );
    assert!(file.template(0).is_none(), "every record is absent");

    let mut table = TextTable::new(SYNTHETIC_SPF, 3).unwrap();
    table.insert(0, &bytes).unwrap();

    // One byte shorter: the walk still succeeds -- every header still fits --
    // but the trailer is gone, so the table refuses it. This is the split
    // between the two minimums the module docs state: `count * 6` bytes for a
    // walk, two more for a file a `TextTable` will accept.
    let cut = bytes.len() - 1;
    let short = TextFile::parse(&bytes[..cut], SYNTHETIC_SPF).unwrap();
    assert_eq!(short.len(), 40);
    assert_eq!(short.trailer(), None);
    assert_eq!(
        table.insert(0, &bytes[..cut]).unwrap_err(),
        TextTableError::TrailerMismatch {
            expected: 0,
            found: None
        }
    );
}

#[test]
fn a_file_too_short_to_hold_its_headers_is_rejected_before_the_walk_starts() {
    // The cheap guard in front of the walk: `strings_per_file` records cannot
    // be promised by a file too small to hold that many headers, and finding
    // that out costs one multiplication rather than a walk.
    let err = TextFile::parse(&[0u8; 5], 1).unwrap_err();
    assert_eq!(
        err,
        TextTableError::StringsPerFileTooLarge {
            strings_per_file: 1,
            needed: 6,
            available: 5,
        }
    );
}

#[test]
fn a_body_that_does_not_fit_is_rejected_before_the_cursor_moves() {
    // `size` claims 40 bytes; the file holds 8.
    let bytes = [0x28, 0x00, 0x00, 0x00, 0x10, 0x00, 0x41, 0x00];
    let err = TextFile::parse(&bytes, 1).unwrap_err();
    assert_eq!(
        err,
        TextTableError::RecordPastEnd {
            record: 0,
            at: 0,
            size: 0x28,
            available: 8
        }
    );
}

#[test]
fn a_file_that_fails_at_the_last_record_is_rejected_whole() {
    // The file is rejected whole, so the records that did parse deliver
    // nothing.
    let mut records: Vec<Rec> = (0..3).map(|_| Rec::utf16("fine")).collect();
    records.push(Rec::new(0x41, 0, &[0x01]));
    let bytes = file_bytes(&records, 0);
    assert!(TextFile::parse(&bytes, 4).is_err());
}

// ---------------------------------------------------------------------------
// `strings_per_file` is a parameter, and it bounds the one
// allocation sized from a caller-supplied count.
// ---------------------------------------------------------------------------

#[test]
fn strings_per_file_of_zero_is_refused_by_both_entry_points() {
    assert_eq!(
        TextFile::parse(&[0, 0], 0).unwrap_err(),
        TextTableError::StringsPerFileZero
    );
    assert_eq!(
        TextTable::new(0, 1).unwrap_err(),
        TextTableError::StringsPerFileZero
    );
}

#[test]
fn a_huge_strings_per_file_is_rejected_before_the_offset_table_is_allocated() {
    // Without the `bounded_count` guard this asks for a 4-billion-entry Vec
    // from an 8-byte input.
    let err = TextFile::parse(&[0u8; 8], u32::MAX).unwrap_err();
    assert_eq!(
        err,
        TextTableError::StringsPerFileTooLarge {
            strings_per_file: u32::MAX,
            needed: (u32::MAX as usize) * STRING_HEADER_BYTES,
            available: 8,
        }
    );
}

#[test]
fn the_record_count_comes_from_the_parameter_and_not_from_the_file() {
    // The same bytes walked as 2 records and as 3. Nothing in the file says
    // which is right; only the trailer disagrees, and only `TextTable` checks
    // it.
    let records: Vec<Rec> = (0..3).map(|_| Rec::utf16("ab")).collect();
    let bytes = file_bytes(&records, 0);
    assert_eq!(TextFile::parse(&bytes, 3).unwrap().len(), 3);
    let short = TextFile::parse(&bytes, 2).unwrap();
    assert_eq!(short.len(), 2);
    assert_eq!(
        short.trailer(),
        None,
        "walking too few records leaves more than two bytes over"
    );
}

// ---------------------------------------------------------------------------
// The trailer: the only self-describing field, and the free check.
// ---------------------------------------------------------------------------

#[test]
fn the_trailer_is_a_language_byte_and_an_index_byte_not_a_u16() {
    // Not a little-endian u16 (that would read 0, 256, ... 25088) and not one
    // number: a language byte, one of the twelve languages, then an index
    // 0..=98.
    let bytes = language_file_bytes(&[Rec::utf16("x")], 0x11, 98);
    let file = TextFile::parse(&bytes, 1).unwrap();
    assert_eq!(
        file.trailer(),
        Some(Trailer {
            language: 0x11,
            file_index: 98
        }),
        "language 0x11 is the twelfth populated file-id row"
    );
    assert_eq!(
        (bytes[bytes.len() - 2], bytes[bytes.len() - 1]),
        (0x11, 98),
        "language first, index last"
    );

    // Language 0 is the one case where the pair reads correctly as a
    // big-endian u16, which is why English alone could not settle this.
    let english = language_file_bytes(&[Rec::utf16("x")], 0, 98);
    assert_eq!(u16::from_be_bytes([0, 98]), 98);
    assert_eq!(
        TextFile::parse(&english, 1).unwrap().trailer(),
        Some(Trailer {
            language: 0,
            file_index: 98
        })
    );
}

#[test]
fn a_table_does_not_reject_a_file_for_its_language() {
    // A `TextTable` makes no claim about which language it holds, so it is not
    // entitled to refuse one. Reading the pair as a big-endian u16 here would
    // accept English and reject the other eleven languages.
    let mut table = TextTable::new(1, 8).unwrap();
    for language in [0u8, 1, 10, 0x11] {
        let bytes = language_file_bytes(&[Rec::utf16("x")], language, 3);
        table.insert(3, &bytes).unwrap_or_else(|e| {
            panic!("language {language} was refused: {e}");
        });
        assert_eq!(
            table.file(3).unwrap().trailer().unwrap().language,
            language,
            "the caller can still see which language it was"
        );
    }
}

#[test]
fn a_table_refuses_a_file_whose_trailer_is_not_its_index() {
    let bytes = file_bytes(&[Rec::utf16("x")], 7);
    let mut table = TextTable::new(1, 8).unwrap();
    assert_eq!(
        table.insert(3, &bytes).unwrap_err(),
        TextTableError::TrailerMismatch {
            expected: 3,
            found: Some(Trailer {
                language: 0,
                file_index: 7
            })
        }
    );
    table.insert(7, &bytes).unwrap();
    assert_eq!(table.len(), 1);
}

// ---------------------------------------------------------------------------
// Absent is not empty.
// ---------------------------------------------------------------------------

#[test]
fn absent_and_empty_are_different_outcomes() {
    // Record 0 is `size == 6`: the string does not exist. Record 1 is a
    // present string of zero characters -- `size == 8`, carrying one NUL code
    // unit, which is the only way to spell "present and empty" in a format
    // where `size == 6` already means absent. The two are distinct outcomes.
    let bytes = file_bytes(&[Rec::absent(), Rec::new(0, MAX_BITS_PER_CHAR, &[0, 0])], 0);
    let file = TextFile::parse(&bytes, 2).unwrap();

    assert!(file.template(0).is_none(), "size == 6 is absent");

    let empty = file.template(1).expect("present, though empty");
    assert_eq!(empty.decode(), Vec::<u16>::new());
    assert_eq!(empty.size(), 8, "an empty string still has a header");
}

#[test]
fn an_out_of_range_record_index_is_none_and_so_is_an_unloaded_file() {
    let bytes = file_bytes(&[Rec::utf16("x")], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    assert!(file.template(1).is_none());

    let mut table = TextTable::new(1, 8).unwrap();
    table.insert(0, &bytes).unwrap();
    assert!(table.template(0).is_some());
    assert!(
        table.template(1).is_none(),
        "id 1 lives in file 1, which is not loaded"
    );
}

// ---------------------------------------------------------------------------
// A `Template` is the whole record.
// ---------------------------------------------------------------------------

#[test]
fn a_template_is_the_whole_record_including_its_six_byte_header() {
    // The header is part of the template: `baseChar` and `bitsPerChar` are
    // read from it to decode.
    let rec = Rec::utf16("hi");
    let bytes = file_bytes(&[rec], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let template = file.template(0).unwrap();

    assert_eq!(template.size(), 10);
    assert_eq!(template.as_bytes().len(), 10);
    assert_eq!(&template.as_bytes()[..STRING_HEADER_BYTES], &bytes[..6]);
    assert_eq!(template.payload().len(), 4);
    assert_eq!(template.payload(), &bytes[6..10]);
}

// ---------------------------------------------------------------------------
// Acceptance vector 1 of 2: the raw-UTF-16 path.
// ---------------------------------------------------------------------------

#[test]
fn raw_utf16_vector_decodes_verbatim() {
    // The shape of every pregame id, including `0x4EA`. The retail bytes for
    // `0x4EA` itself are asserted in `src/real_text_tables.rs`; this is the
    // same path with a vector that does not need the 4.2 GB archive.
    let expected = "Guild Wars was unable to connect to the game server.";
    let bytes = file_bytes(&[Rec::utf16(expected)], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let template = file.template(0).unwrap();

    assert!(template.is_raw_utf16());
    assert_eq!(template.base_char(), 0);
    assert_eq!(template.bits_per_char(), 16);
    assert_eq!(text(&template.decode()), expected);
}

#[test]
fn raw_utf16_stops_at_an_embedded_nul() {
    // An embedded NUL ends the text. No retail record exercises this: none of
    // the 26,912 non-absent raw-UTF-16 records in language 0 contains a NUL
    // unit.
    let mut payload = Vec::new();
    for unit in "ab\u{0}cd".encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    let bytes = file_bytes(&[Rec::new(0, MAX_BITS_PER_CHAR, &payload)], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    assert_eq!(text(&file.template(0).unwrap().decode()), "ab");
}

#[test]
fn all_three_raw_utf16_clauses_are_load_bearing() {
    // Three retail language-0 records have
    // `bitsPerChar == 16` with `baseChar != 0` and take the bit-unpack path.
    // Dropping either of the other two clauses mis-decodes them.
    let payload = [0x41, 0x00, 0x42, 0x00];
    let cases = [
        (0u16, 16u8, 4usize, true), // all three hold
        (0x41, 16, 4, false),       // baseChar != 0
        (0, 7, 4, false),           // bitsPerChar != 16
        (0, 16, 3, false),          // odd payload length
    ];
    for (base_char, bits, len, expect_raw) in cases {
        let bytes = file_bytes(&[Rec::new(base_char, bits, &payload[..len])], 0);
        let file = TextFile::parse(&bytes, 1).unwrap();
        assert_eq!(
            file.template(0).unwrap().is_raw_utf16(),
            expect_raw,
            "base_char {base_char:#x}, bits {bits}, payload {len}"
        );
    }
}

// ---------------------------------------------------------------------------
// Acceptance vector 2 of 2: the bit-packed majority. See the module docs for
// where these bytes come from and why they are not retail bytes.
// ---------------------------------------------------------------------------

/// `bitsPerChar == 7` is 65% of the retail records on its own.
///
/// The eleven symbols are `0x26 0x40 0x53 0x44 0x1B 0x14 0x08 0x09 0x0A 0x02
/// 0x14`, LSB-first at 7 bits each. Four of them index the `baseChar == 0x41`
/// alphabet (`base - 0x20 + symbol`) and seven index [`CHAR_TABLE`], so the
/// vector fails if either half of [`crate::decode`]'s symbol mapping is wrong,
/// and it fails if the reservoir is MSB-first.
const PACKED_VECTOR: [u8; 10] = [0x26, 0xE0, 0x94, 0xB8, 0xA1, 0x20, 0x12, 0x0A, 0x01, 0x05];

#[test]
fn bit_packed_vector_decodes_through_the_char_table_and_the_alphabet() {
    let bytes = file_bytes(&[Rec::new(0x41, 7, &PACKED_VECTOR)], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let template = file.template(0).unwrap();

    assert!(!template.is_raw_utf16());
    assert_eq!(template.bits_per_char(), 7);
    assert_eq!(template.base_char(), 0x41);
    // 10 bytes * 8 / 7 = 11 symbols; the 3 leftover bits hold no symbol.
    assert_eq!(template.max_decoded_units(), 11);
    assert_eq!(text(&template.decode()), "Gate %str1%");
}

#[test]
fn a_zero_symbol_ends_the_string_and_the_rest_of_the_payload_is_ignored() {
    let mut payload = PACKED_VECTOR.to_vec();
    // The same eleven symbols, then `0x00`, then two `0x7F`s.
    payload.extend_from_slice(&[0xF0, 0xFF, 0x03]);
    let bytes = file_bytes(&[Rec::new(0x41, 7, &payload)], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let template = file.template(0).unwrap();

    assert_eq!(template.max_decoded_units(), 14);
    assert_eq!(text(&template.decode()), "Gate %str1%");
}

#[test]
fn the_char_table_is_thirty_two_distinct_ascii_units() {
    // Index 0 is the terminator and is never emitted; the rest are distinct
    // ASCII, and spell `%str1%` in six symbols.
    assert_eq!(CHAR_TABLE.len(), 32);
    assert_eq!(CHAR_TABLE[0], 0);
    let rest = &CHAR_TABLE[1..];
    assert!(rest.iter().all(|&u| u != 0 && u < 0x80));
    let mut sorted = rest.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 31, "pairwise distinct");
    assert!("%str1%".encode_utf16().all(|u| CHAR_TABLE.contains(&u)));
}

// ---------------------------------------------------------------------------
// The allocation bound the module docs claim.
// ---------------------------------------------------------------------------

#[test]
fn the_sixteen_times_expansion_is_reachable_not_theoretical() {
    // One bit per symbol: symbol 1 is the character `0`, so a payload of set
    // bits decodes to eight code units per byte. This is the shape of the
    // 524,232-unit worst case in the module docs, at a size a test can hold.
    let payload = [0xFFu8; 64];
    let bytes = file_bytes(&[Rec::new(0x41, 1, &payload)], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let template = file.template(0).unwrap();

    assert_eq!(template.max_decoded_units(), 512);
    let decoded = template.decode();
    assert_eq!(decoded.len(), 512);
    assert_eq!(text(&decoded), "0".repeat(512));
}

#[test]
fn decoding_never_exceeds_the_stated_bound() {
    // Swept rather than spot-checked: every legal `bitsPerChar`, against a
    // payload that never emits a terminator at any width.
    let payload: Vec<u8> = (0..64u8).map(|n| n | 0x11).collect();
    for bits in 1..=MAX_BITS_PER_CHAR {
        let bytes = file_bytes(&[Rec::new(0x41, bits, &payload)], 0);
        let file = TextFile::parse(&bytes, 1).unwrap();
        let template = file.template(0).unwrap();
        assert!(
            template.decode().len() <= template.max_decoded_units(),
            "bits {bits}"
        );
    }
}

// ---------------------------------------------------------------------------
// The id partition, and the shape of the `TemplateSource` seam.
// ---------------------------------------------------------------------------

#[test]
fn an_id_partitions_as_divmod_strings_per_file() {
    let per_file = 4u32;
    let mut table = TextTable::new(per_file, 8).unwrap();
    for file_index in 0..3u8 {
        let records: Vec<Rec> = (0..per_file)
            .map(|record| Rec::utf16(&format!("f{file_index}r{record}")))
            .collect();
        table
            .insert(u32::from(file_index), &file_bytes(&records, file_index))
            .unwrap();
    }
    assert_eq!(table.strings_per_file(), per_file);
    assert_eq!(table.len(), 3);

    // id 9 -> file 2, record 1.
    assert_eq!(text(&table.template(9).unwrap()), "f2r1");
    assert_eq!(text(&table.template(0).unwrap()), "f0r0");
    assert_eq!(text(&table.template(11).unwrap()), "f2r3");
    assert!(table.template(12).is_none(), "file 3 is not loaded");
}

#[test]
fn the_template_source_impl_delegates_and_invents_no_fallback() {
    // The seam itself, exercised through the TRAIT rather than through the
    // inherent method -- the inherent one is what the test above pins. This
    // is what fails if the impl is ever given a fallback of its own: a body
    // that answered `Some(vec![])` for a missing id would satisfy the
    // signature, satisfy `substitute`, and put an empty label on a button.
    let bytes = file_bytes(&[Rec::utf16("ok"), Rec::absent()], 0);
    let mut table = TextTable::new(2, 8).unwrap();
    table.insert(0, &bytes).unwrap();

    assert_eq!(
        text(&eden_text::TemplateSource::template(&table, 0).unwrap()),
        "ok"
    );
    assert!(
        table.template(1).is_none(),
        "an absent record is an absence through the trait too"
    );
    assert!(
        eden_text::TemplateSource::template(&table, 2).is_none(),
        "an id in an unloaded file is an absence, not an empty string"
    );
}

// ---------------------------------------------------------------------------
// Unresolved survives as itself: three outcomes, and no invented fallback.
// ---------------------------------------------------------------------------

#[test]
fn lookup_keeps_the_three_kinds_of_answer_apart() {
    // Record 0 absent, record 1 present but empty, record 2 present with text;
    // file 1 never loaded. Four facts, four different answers -- and the
    // `Option`-shaped `template` collapses three of them, which is why
    // `lookup` exists.
    let bytes = file_bytes(
        &[
            Rec::absent(),
            Rec::new(0, MAX_BITS_PER_CHAR, &[0, 0]),
            Rec::utf16("Play"),
        ],
        0,
    );
    let mut table = TextTable::new(3, 8).unwrap();
    table.insert(0, &bytes).unwrap();

    assert_eq!(table.lookup(0), Lookup::Absent, "size == 6: no such string");
    assert!(
        matches!(table.lookup(1), Lookup::Found(t) if t.decode().is_empty()),
        "present and empty is NOT absent"
    );
    assert!(matches!(table.lookup(2), Lookup::Found(_)));
    assert_eq!(
        table.lookup(3),
        Lookup::FileNotLoaded { file_index: 1 },
        "nothing is known about this id, which is not the same as the string \
         not existing"
    );

    // `template` is the narrow, trait-shaped view and discards the reason.
    assert_eq!(table.template(0), None);
    assert_eq!(table.template(1), Some(Vec::new()));
    assert_eq!(table.template(3), None);
}

#[test]
fn an_empty_table_answers_every_id_without_faulting() {
    // `REQUIRED_TABLES` is empty, so a table with no files is a normal runtime
    // state. Every id must degrade to an answer the caller can act on -- never
    // a panic, and never an invented label.
    let table = TextTable::new(1024, 99).unwrap();
    assert!(table.is_empty());
    assert_eq!(table.id_space(), 101_376, "99 files * 1024 strings");

    // In range: the extraction has not happened yet. Retryable.
    for id in [0u32, 8, 0x4EA, 0x1857B] {
        assert_eq!(
            table.lookup(id),
            Lookup::FileNotLoaded {
                file_index: id.checked_div(1024).unwrap()
            }
        );
        assert_eq!(table.template(id), None);
    }

    // Past the end: no file will ever make this resolve. NOT retryable, and a
    // caller that cannot tell these apart cannot tell "wait for the
    // extraction" from "this id is a bug".
    for id in [table.id_space(), table.id_space() + 1, u32::MAX] {
        assert_eq!(table.lookup(id), Lookup::OutOfRange { id_space: 101_376 });
        assert_eq!(table.template(id), None);
    }
}

#[test]
fn a_file_index_past_the_declared_count_is_refused() {
    // A table that accepted file 200 of a 99-file language would answer ids
    // that do not exist.
    let mut table = TextTable::new(1, 4).unwrap();
    assert_eq!(table.files_per_language(), 4);
    assert_eq!(table.id_space(), 4);
    assert_eq!(
        table
            .insert(4, &file_bytes(&[Rec::utf16("x")], 4))
            .unwrap_err(),
        TextTableError::FileIndexOutOfRange {
            file_index: 4,
            files_per_language: 4
        }
    );
    assert_eq!(
        TextTable::new(4, 0).unwrap_err(),
        TextTableError::FilesPerLanguageZero
    );
}

#[test]
fn debug_shows_counts_and_never_content() {
    let bytes = file_bytes(&[Rec::utf16("secret retail string")], 0);
    let file = TextFile::parse(&bytes, 1).unwrap();
    let rendered = format!("{file:?}");
    assert!(rendered.contains("records: 1"), "{rendered}");
    assert!(!rendered.contains("secret"), "{rendered}");

    let template: Template<'_> = file.template(0).unwrap();
    let rendered = format!("{template:?}");
    assert!(rendered.contains("raw_utf16: true"), "{rendered}");
    assert!(!rendered.contains("secret"), "{rendered}");
}
