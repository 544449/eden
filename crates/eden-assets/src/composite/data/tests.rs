#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_possible_truncation,
    reason = "test arithmetic over small known values"
)]

use super::*;
use crate::composite::layout::Sex;

/// Builds a file in the on-disk shape: `race_count`, then the lists, then
/// the sparse records.
fn build(races: usize, lists: &[&[u16]], records: &[(u32, &[u32])]) -> Vec<u8> {
    let mut out = vec![u8::try_from(races).unwrap()];
    let want = races * LISTS_PER_RACE;
    for i in 0..want {
        let list: &[u16] = lists.get(i).copied().unwrap_or(&[]);
        out.extend_from_slice(&u16::try_from(list.len()).unwrap().to_le_bytes());
        for id in list {
            out.extend_from_slice(&id.to_le_bytes());
        }
    }
    for (flags, fields) in records {
        out.extend_from_slice(&flags.to_le_bytes());
        for f in *fields {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    out
}

#[test]
fn minimum_valid_input_is_one_byte() {
    let d = CompositeData::parse(&[0]).unwrap();
    assert_eq!(d.race_count(), 0);
    assert_eq!(d.id_count(), 0);
    assert_eq!(d.items(), []);
    assert!(CompositeData::parse(&[]).is_err());
}

/// The presence mask scatters fields to `ctz(bit) + 1`, and every absent
/// word stays zero. A dense reading would put them in the wrong slots.
#[test]
fn sparse_records_expand_to_the_right_words() {
    // mask 0x21 == bits 0 and 5 == words 1 and 6 == both sexes'
    // geometries.
    let bytes = build(0, &[], &[(0x0444_0021, &[0x2_6808, 0x2_6809])]);
    let d = CompositeData::parse(&bytes).unwrap();
    let it = d.items()[0];
    assert_eq!(it.flags, 0x0444_0021);
    let sex = |n| Sex::new(n).expect("sex in range");
    assert_eq!(it.files(sex(0)).geometry, 0x2_6808);
    assert_eq!(it.files(sex(1)).geometry, 0x2_6809);
    assert_eq!(it.files(sex(0)).colour_a, 0);
    assert_eq!(it.files(sex(1)).mask_b, 0);
    assert_eq!(it.ground_file_id, 0);
}

/// Every one of the eleven bits, in order, lands in its own word.
#[test]
fn every_presence_bit_maps_to_its_own_word() {
    for bit in 0..11u32 {
        let bytes = build(0, &[], &[(1 << bit, &[0xAA00 + bit])]);
        let d = CompositeData::parse(&bytes).unwrap();
        let words = d.items()[0].words();
        for (i, &w) in words.iter().enumerate() {
            let expect = if i == 0 {
                1 << bit
            } else if i == bit as usize + 1 {
                0xAA00 + bit
            } else {
                0
            };
            assert_eq!(w, expect, "bit {bit}, word {i}");
        }
    }
}

/// Composite item validation: id 0, an id past the end and a record whose word
/// 0 is at or below `0x037fffff` fail; a word above it passes.
#[test]
fn validate_skips_what_the_client_skips() {
    let bytes = build(0, &[], &[(0, &[]), (0x0380_0000, &[]), (0x0340_0000, &[])]);
    let d = CompositeData::parse(&bytes).unwrap();
    assert!(!d.validates(0));
    assert!(d.validates(1));
    assert!(!d.validates(2));
    assert!(!d.validates(3));
    assert!(!d.validates(54_211));
}

/// The composite item type: word 0 `>> 22`, `0x14` with no record. Catches a
/// masked or shifted-wrong type.
#[test]
fn item_type_is_the_top_ten_bits() {
    let bytes = build(0, &[], &[(0, &[]), (0x13 << 22, &[])]);
    let d = CompositeData::parse(&bytes).unwrap();
    assert_eq!(d.item_type(1), 0x13);
    assert_eq!(d.item_type(0), 0x14, "id 0 is refused");
    assert_eq!(d.item_type(9), 0x14, "past the end");
}

/// Bits above the mask are flags, not presence, and consume no field.
#[test]
fn flag_bits_above_the_mask_consume_nothing() {
    let bytes = build(0, &[], &[(0xFFFF_F800, &[])]);
    let d = CompositeData::parse(&bytes).unwrap();
    assert_eq!(d.items().len(), 1);
    assert_eq!(d.items()[0].flags, 0xFFFF_F800);
    assert_eq!(d.items()[0].words()[1..], [0; 11]);
}

#[test]
fn lists_concatenate_into_one_pool_and_slice_back_out() {
    let a: &[u16] = &[11, 12, 13];
    let b: &[u16] = &[46];
    let mut lists: Vec<&[u16]> = vec![&[]; LISTS_PER_RACE];
    lists[0] = a;
    lists[1] = b;
    // profession 1, type 0 is list index 20.
    lists[COMPOSITE_TYPES] = a;
    let bytes = build(1, &lists, &[]);
    let d = CompositeData::parse(&bytes).unwrap();
    assert_eq!(d.race_count(), 1);
    assert_eq!(d.id_count(), a.len() * 2 + b.len());
    assert_eq!(d.ids(0, 0, 0), a);
    assert_eq!(d.ids(0, 0, 1), b);
    assert_eq!(d.ids(0, 0, 2), []);
    assert_eq!(d.ids(0, 1, 0), a);
    // Out of range in every axis is empty, never a panic.
    assert_eq!(d.ids(9, 0, 0), []);
    assert_eq!(d.ids(0, CHAR_PROFESSIONS, 0), []);
    assert_eq!(d.ids(0, 0, COMPOSITE_TYPES), []);
}

/// the id-list lookup's campaign fallback: an empty
/// (race, profession, type) list is re-read at the race implied by the
/// profession's home campaign, through the profession-chapter table.
///
/// Without it a Tyrian-created
/// Dervish resolves to nothing where retail renders Nightfall geometry.
#[test]
fn an_empty_list_falls_back_to_the_professions_campaign_race() {
    // Made-up chapters: 7 and 8 -> 3 (race 2), 9 and 10 -> 2 (race 1).
    use_test_profession_chapters();
    let core: &[u16] = &[11, 12];
    let factions: &[u16] = &[21];
    let nightfall: &[u16] = &[31, 32, 33];
    let mut lists: Vec<&[u16]> = vec![&[]; 3 * LISTS_PER_RACE];
    let at =
        |race: usize, prof: usize, ty: usize| race * LISTS_PER_RACE + prof * COMPOSITE_TYPES + ty;
    // Type 5, one list per campaign race, and nothing at race 0 for the
    // four professions whose chapter is not 0.
    lists[at(0, 0, 5)] = core;
    lists[at(2, 7, 5)] = factions;
    lists[at(2, 8, 5)] = factions;
    lists[at(1, 9, 5)] = nightfall;
    lists[at(1, 10, 5)] = nightfall;
    let d = CompositeData::parse(&build(3, &lists, &[])).unwrap();

    // Professions 7 and 8 -> chapter 3 -> race 2; 9 and 10 -> chapter 2
    // -> race 1. The race the caller asked for does not appear in the
    // answer at all.
    for race in 0..3 {
        for prof in [7, 8] {
            assert_eq!(
                d.ids_with_fallback(race, prof, 5),
                factions,
                "r{race} p{prof}"
            );
        }
        for prof in [9, 10] {
            assert_eq!(
                d.ids_with_fallback(race, prof, 5),
                nightfall,
                "r{race} p{prof}"
            );
        }
    }

    // And the stored table really is empty at the race the caller named,
    // so those answers came from the fallback and not from the entry.
    for race in [0, 1] {
        assert_eq!(d.ids(race, 7, 5), []);
    }
    for race in [0, 2] {
        assert_eq!(d.ids(race, 9, 5), []);
    }

    // Chapter 0 professions fall back to race 0, which is where they
    // already are: a core profession is unaffected.
    assert_eq!(d.ids_with_fallback(2, 0, 5), core);
    assert_eq!(d.ids_with_fallback(0, 0, 5), core);

    // A non-empty list is never overridden.
    assert_eq!(d.ids_with_fallback(2, 7, 5), factions);
    assert_eq!(d.ids(2, 7, 5), factions);

    // Still empty when the fallback race has nothing either.
    assert_eq!(d.ids_with_fallback(0, 9, 6), []);
}

/// The two guards the client puts around the fallback: a race index past
/// the table returns nothing **without** falling back, and a fallback race
/// past the table is clamped to 0.
#[test]
fn the_fallback_is_guarded_at_both_ends() {
    // Made-up chapters: 7 and 8 -> 3 (race 2), 9 and 10 -> 2 (race 1).
    use_test_profession_chapters();
    let nightfall: &[u16] = &[31];
    let mut lists: Vec<&[u16]> = vec![&[]; 3 * LISTS_PER_RACE];
    lists[2 * LISTS_PER_RACE + 7 * COMPOSITE_TYPES + 5] = nightfall;
    let d = CompositeData::parse(&build(3, &lists, &[])).unwrap();
    // The race check comes before the fallback, so an out-of-range race gets no
    // geometry at all.
    assert_eq!(d.ids_with_fallback(3, 7, 5), []);
    assert_eq!(d.ids_with_fallback(usize::MAX, 7, 5), []);
    assert_eq!(d.ids_with_fallback(0, 7, 5), nightfall);

    // One race only: chapter 3 (profession 7) -> race 2 is past the table, so the client
    // re-reads race 0 rather than indexing out of bounds.
    let only: &[u16] = &[7];
    let mut one: Vec<&[u16]> = vec![&[]; LISTS_PER_RACE];
    one[7 * COMPOSITE_TYPES + 5] = only;
    let d1 = CompositeData::parse(&build(1, &one, &[])).unwrap();
    assert_eq!(d1.ids_with_fallback(0, 7, 5), only);

    // Out of range in profession or type stays empty, never a panic.
    assert_eq!(d.ids_with_fallback(0, CHAR_PROFESSIONS, 5), []);
    assert_eq!(d.ids_with_fallback(0, 7, COMPOSITE_TYPES), []);
}

/// Every prefix that does not land on a record boundary is refused, and
/// no prefix panics. The two that *do* land on one are well-formed
/// shorter files with fewer records — which is the record stream's whole
/// framing property, so the test asserts that rather than papering over
/// it.
#[test]
fn truncation_is_refused_except_on_a_record_boundary() {
    let bytes = build(1, &[&[1, 2, 3]], &[(0x21, &[7, 8]), (0x3, &[9, 10])]);
    // 1 race-count byte + 220 lists (2 bytes each) + 3 ids.
    let lists_end = 1 + LISTS_PER_RACE * 2 + 3 * 2;
    let boundaries = [lists_end, lists_end + 12, lists_end + 24];
    assert_eq!(boundaries[2], bytes.len());
    for n in 0..=bytes.len() {
        let got = CompositeData::parse(&bytes[..n]);
        if let Some(i) = boundaries.iter().position(|&b| b == n) {
            let d = got.unwrap_or_else(|e| panic!("len {n}: {e}"));
            assert_eq!(d.items().len(), i, "len {n}");
            assert_eq!(d.ids(0, 0, 0), &[1u16, 2, 3][..]);
        } else {
            assert!(got.is_err(), "len {n} should not parse");
        }
    }
}

/// A record whose mask promises more fields than the file holds.
#[test]
fn a_record_promising_absent_fields_is_refused() {
    let mut bytes = build(0, &[], &[]);
    bytes.extend_from_slice(&0x7FFu32.to_le_bytes()); // 11 fields promised
    bytes.extend_from_slice(&1u32.to_le_bytes()); // only one supplied
    let err = CompositeData::parse(&bytes).unwrap_err();
    assert!(matches!(err, DataError::Cursor(_)), "{err}");
}

/// A list whose count runs past the end of the file.
#[test]
fn a_list_promising_absent_ids_is_refused() {
    let mut bytes = vec![1u8];
    bytes.extend_from_slice(&0xFFFFu16.to_le_bytes());
    assert!(CompositeData::parse(&bytes).is_err());
}

#[test]
fn trailing_bytes_are_refused_with_their_count() {
    for extra in 1..=3usize {
        let mut bytes = build(0, &[], &[(0x1, &[5])]);
        bytes.extend(std::iter::repeat_n(0xABu8, extra));
        match CompositeData::parse(&bytes) {
            Err(DataError::TrailingBytes { count }) => assert_eq!(count, extra),
            other => panic!("{extra} trailing bytes: {other:?}"),
        }
    }
}

// === The retail file ===
//
// `.gitignore` forbids committing anything lifted out of the archive, so the
// artefact here is the expected aggregate, not the payload. Produce the
// input with:
//
//   1. `eden-container`: `LegacyArchive::open`, `find_mft_index(0x33EA)`,
//      `read_raw`;
//   2. `eden-compress`: `decompress_into`, sized by the extent's trailing
//      `u32` (105531);
//
// then point `EDEN_COMPOSITE_DATA` at the decompressed blob. The env var
// rather than a hardcoded path is deliberate: this crate has no
// dependency on either of those crates, and this test must not create one.

/// The aggregates of file id 13290 in the retail archive (the archive sha256 of
/// the on-disk extent
/// `d92acf65547122966659f3232a7be3b79a5072212dd6d79a3079cf090d36fed8`).
const RETAIL_PLAIN_LEN: usize = 105_531;
const RETAIL_RACES: usize = 4;
const RETAIL_IDS: usize = 3803;
const RETAIL_ITEMS: usize = 3803;
const RETAIL_PRESENT_FIELDS: usize = 20238;

fn retail_blob() -> Option<Vec<u8>> {
    let path = std::env::var_os("EDEN_COMPOSITE_DATA")?;
    std::fs::read(path).ok()
}

#[test]
#[ignore = "needs EDEN_COMPOSITE_DATA; see the comment above this test"]
fn the_retail_file_parses_exactly() {
    let Some(bytes) = retail_blob() else {
        println!("skipped: EDEN_COMPOSITE_DATA is unset or unreadable");
        return;
    };
    assert_eq!(bytes.len(), RETAIL_PLAIN_LEN, "not the expected record");
    let d = CompositeData::parse(&bytes).expect("retail file parses");
    assert_eq!(d.race_count(), RETAIL_RACES);
    assert_eq!(d.id_count(), RETAIL_IDS);
    assert_eq!(d.items().len(), RETAIL_ITEMS);

    // THE structural invariant, and it is much stronger than "every id
    // is in range": across all 880 lists the ids are a **permutation of
    // 0..items.len()** -- every record listed exactly once, nothing
    // listed twice, nothing unlisted. The lists partition the item table.
    // A wrong list nesting order, or a mis-sized list, still parses; it
    // does not survive this.
    let mut seen = vec![false; d.items().len()];
    let mut total = 0usize;
    for race in 0..d.race_count() {
        for prof in 0..CHAR_PROFESSIONS {
            for ty in 0..COMPOSITE_TYPES {
                for &id in d.ids(race, prof, ty) {
                    let slot = seen
                        .get_mut(usize::from(id))
                        .unwrap_or_else(|| panic!("id {id} is past the item table"));
                    assert!(!*slot, "id {id} appears in more than one list");
                    *slot = true;
                    total += 1;
                }
            }
        }
    }
    assert_eq!(total, RETAIL_IDS);
    assert!(
        seen.iter().all(|&b| b),
        "some item record is listed nowhere"
    );

    // Record 0 is the "no item" sentinel: it is all-zero, it is listed
    // exactly once, and the item lookup refuses id 0 so the
    // client never hands it out. Every other id resolves.
    assert_eq!(d.items()[0], CompositeItem::default());
    assert!(d.item(0).is_none());
    assert!(d.item(1).is_some());

    let mut present = 0usize;
    for item in d.items() {
        present += (item.flags & PRESENCE_MASK).count_ones() as usize;
    }
    assert_eq!(present, RETAIL_PRESENT_FIELDS);
}
