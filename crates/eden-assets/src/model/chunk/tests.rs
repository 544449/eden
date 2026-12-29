// Test scaffolding only: the arithmetic below sizes synthetic sections
// from literal counts, where an overflow would be a bug in the test.
#![allow(clippy::arithmetic_side_effects)]

use super::super::GEOSET_COUNT_OFFSET;
use super::{
    GeometryChunkError, SECTION_FLAG_TABLE_2E, SECTION_FLAG_TABLE_30, TABLE_2E_PROLOGUE_LEN,
    TABLE_2E_STRIDE, TABLE_30_COUNT_OFFSET, TABLE_30_STRIDE, locate_geoset_array,
};
use crate::material::{GEOMETRY_VERSION, MIN_CHUNK_LEN};

/// A geometry-chunk header declaring no materials and no pre-material
/// tables, so the material area is exactly [`MIN_CHUNK_LEN`] bytes.
fn header(section_flags: u8, geoset_count: u32, table_30_count: u16) -> Vec<u8> {
    let mut b = vec![0u8; MIN_CHUNK_LEN];
    b[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    b[0x08] = section_flags;
    b[GEOSET_COUNT_OFFSET..GEOSET_COUNT_OFFSET + 4].copy_from_slice(&geoset_count.to_le_bytes());
    b[TABLE_30_COUNT_OFFSET..TABLE_30_COUNT_OFFSET + 2]
        .copy_from_slice(&table_30_count.to_le_bytes());
    b
}

/// One `0x2E` record whose every size-bearing field is zero, so its
/// payload is `0xC * n14` and nothing else. With `n14 = 0` the payload is
/// empty.
fn quiet_2e_record() -> Vec<u8> {
    vec![0u8; TABLE_2E_STRIDE]
}

/// The `0x2E` prologue: eight bytes with the record count at `+0x04`.
fn prologue(count: u32) -> Vec<u8> {
    let mut b = vec![0u8; TABLE_2E_PROLOGUE_LEN];
    b[4..8].copy_from_slice(&count.to_le_bytes());
    b
}

/// One `0x30` record declaring `a` trailer records of `0x18` and `b` of
/// `0x10`.
fn record_30(a: u32, b: u32) -> Vec<u8> {
    let mut r = vec![0u8; TABLE_30_STRIDE];
    r[0x28..0x2C].copy_from_slice(&a.to_le_bytes());
    r[0x2C..0x30].copy_from_slice(&b.to_le_bytes());
    r
}

/// With neither gate set, the array starts immediately after the material
/// area — which is the case `MaterialSection::consumed_bytes` alone would
/// have got right, and the only one.
#[test]
fn with_no_optional_section_the_array_follows_the_materials() {
    let chunk = header(0, 3, 0);
    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(found.material_end(), MIN_CHUNK_LEN);
    assert_eq!(found.offset(), MIN_CHUNK_LEN);
    assert_eq!(found.count(), 3);
    assert_eq!(found.bytes(), []);
}

/// The `0x2E` gate moves the array by the prologue plus the records. This
/// is the offset `consumed_bytes` alone gets **wrong**, and by exactly
/// this much.
#[test]
fn the_2e_section_moves_the_array_by_its_prologue_and_records() {
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(2));
    chunk.extend(quiet_2e_record());
    chunk.extend(quiet_2e_record());
    let tail = vec![0xEEu8; 16];
    chunk.extend(&tail);

    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(found.material_end(), MIN_CHUNK_LEN);
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + 2 * TABLE_2E_STRIDE
    );
    assert_eq!(found.bytes(), &tail[..]);
}

/// A `0x2E` record's payload is sized by its own fields, so two records
/// with different fields are not a fixed stride apart. `+0x13` and `+0x14`
/// are the cheapest pair to show it: payload = `(f13 * 8 + 0xC) * n14`.
#[test]
fn a_2e_record_carries_a_payload_its_own_fields_size() {
    for (f13, n14) in [(0u8, 1u16), (1, 1), (3, 2), (0, 5)] {
        let mut record = quiet_2e_record();
        record[0x13] = f13;
        record[0x14..0x16].copy_from_slice(&n14.to_le_bytes());
        // Flags bit 0x02 set so the `n14 - f28` term is zero.
        record[0x0C] = 0x02;

        let payload = (usize::from(f13) * 8 + 0xC) * usize::from(n14);
        let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
        chunk.extend(prologue(1));
        chunk.extend(record);
        chunk.extend(vec![0u8; payload]);

        let found = locate_geoset_array(&chunk, 0).unwrap();
        assert_eq!(
            found.offset(),
            MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE + payload,
            "f13 {f13}, n14 {n14}"
        );
    }
}

/// Flags bit `0x02` clear brings `+0x28` into the size, and bit `0x40`
/// clear swaps `+0x1A` in for `+0x14`. Both branches, both directions.
#[test]
fn the_two_flag_branches_change_the_payload_size() {
    // d = n14 - f28 = 5 - 2 = 3, contributing (3 + 0) * 9 * 2 = 54.
    let mut record = quiet_2e_record();
    record[0x14..0x16].copy_from_slice(&5u16.to_le_bytes());
    record[0x28..0x2A].copy_from_slice(&2u16.to_le_bytes());
    let payload_with_d = 0xC * 5 + 3 * 9 * 2;

    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(1));
    chunk.extend(&record);
    chunk.extend(vec![0u8; payload_with_d]);
    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE + payload_with_d
    );

    // Bit 0x02 set zeroes `d`, so the same record is 54 bytes shorter.
    let mut masked = record.clone();
    masked[0x0C] = 0x02;
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(1));
    chunk.extend(&masked);
    chunk.extend(vec![0u8; 0xC * 5]);
    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE + 0xC * 5
    );

    // Bit 0x40 clear takes `v` from `+0x1A` rather than from `+0x14`;
    // `v` is doubled inside the doubled inner sum, so +1 there is +4.
    let mut with_v = quiet_2e_record();
    with_v[0x0C] = 0x02;
    with_v[0x1A..0x1E].copy_from_slice(&1u32.to_le_bytes());
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(1));
    chunk.extend(&with_v);
    chunk.extend(vec![0u8; 4]);
    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE + 4
    );

    // Bit 0x40 set ignores `+0x1A` entirely, so the same record is empty.
    let mut ignored = with_v.clone();
    ignored[0x0C] = 0x02 | 0x40;
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(1));
    chunk.extend(&ignored);
    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE
    );
}

/// The `0x30` gate: `count` records, then `ΣA` × `0x18` + `ΣB` × `0x10`.
#[test]
fn the_30_section_moves_the_array_by_its_records_and_trailer() {
    let mut chunk = header(SECTION_FLAG_TABLE_30, 1, 2);
    chunk.extend(record_30(1, 2));
    chunk.extend(record_30(3, 1));
    // ΣA = 4, ΣB = 3.
    let trailer = 4 * 0x18 + 3 * 0x10;
    chunk.extend(vec![0u8; trailer]);
    let tail = vec![0xCCu8; 8];
    chunk.extend(&tail);

    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + 2 * TABLE_30_STRIDE + trailer
    );
    assert_eq!(found.bytes(), &tail[..]);
}

/// Both gates at once, in the client's order: `0x2E` first, then `0x30`.
/// Swapping them lands the array `TABLE_2E_PROLOGUE_LEN` bytes out on
/// every model that has both.
#[test]
fn both_sections_are_walked_in_the_clients_order() {
    let mut chunk = header(SECTION_FLAG_TABLE_2E | SECTION_FLAG_TABLE_30, 1, 1);
    chunk.extend(prologue(1));
    chunk.extend(quiet_2e_record());
    chunk.extend(record_30(1, 1));
    let trailer = 0x18 + 0x10;
    chunk.extend(vec![0u8; trailer]);

    let found = locate_geoset_array(&chunk, 0).unwrap();
    assert_eq!(
        found.offset(),
        MIN_CHUNK_LEN + TABLE_2E_PROLOGUE_LEN + TABLE_2E_STRIDE + TABLE_30_STRIDE + trailer
    );
}

#[test]
fn a_zero_count_in_either_section_is_refused() {
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(0));
    assert_eq!(
        locate_geoset_array(&chunk, 0).unwrap_err(),
        GeometryChunkError::Table2eCountZero
    );

    let chunk = header(SECTION_FLAG_TABLE_30, 1, 0);
    assert_eq!(
        locate_geoset_array(&chunk, 0).unwrap_err(),
        GeometryChunkError::Table30CountZero
    );
}

#[test]
fn a_thirty_stride_section_summing_to_zero_is_refused() {
    for (a, b) in [(0u32, 1u32), (1, 0), (0, 0)] {
        let mut chunk = header(SECTION_FLAG_TABLE_30, 1, 1);
        chunk.extend(record_30(a, b));
        chunk.extend(vec![0u8; 0x100]);
        assert_eq!(
            locate_geoset_array(&chunk, 0).unwrap_err(),
            GeometryChunkError::Table30EmptySum {
                sum_18: u64::from(a),
                sum_10: u64::from(b),
            },
            "a {a}, b {b}"
        );
    }
}

/// `+0x28 > +0x14` with flags bit `0x02` clear wraps in the client and is
/// refused here by name.
#[test]
fn a_2e_record_whose_span_underflows_is_refused() {
    let mut record = quiet_2e_record();
    record[0x14..0x16].copy_from_slice(&1u16.to_le_bytes());
    record[0x28..0x2A].copy_from_slice(&9u16.to_le_bytes());
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(1));
    chunk.extend(record);
    chunk.extend(vec![0u8; 0x400]);

    assert_eq!(
        locate_geoset_array(&chunk, 0).unwrap_err(),
        GeometryChunkError::Table2eSpanUnderflow {
            index: 0,
            minuend: 1,
            subtrahend: 9,
        }
    );
}

/// The divergence recorded in the module docs: the client does not check that
/// the prologue fits. Eden refuses.
#[test]
fn a_prologue_that_does_not_fit_is_a_cursor_error_not_a_wild_read() {
    for short in 0..TABLE_2E_PROLOGUE_LEN {
        let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
        chunk.extend(vec![0u8; short]);
        assert!(
            matches!(
                locate_geoset_array(&chunk, 0),
                Err(GeometryChunkError::Cursor(_))
            ),
            "{short} bytes of prologue"
        );
    }
}

/// Truncation anywhere in either section is an error, never a partial
/// walk that reports a plausible offset.
#[test]
fn every_truncation_of_a_two_section_chunk_is_refused() {
    let mut full = header(SECTION_FLAG_TABLE_2E | SECTION_FLAG_TABLE_30, 1, 1);
    full.extend(prologue(1));
    full.extend(quiet_2e_record());
    full.extend(record_30(1, 1));
    full.extend(vec![0u8; 0x18 + 0x10]);

    assert!(locate_geoset_array(&full, 0).is_ok());
    for cut in 0..full.len() {
        assert!(
            locate_geoset_array(&full[..cut], 0).is_err(),
            "prefix of {cut} bytes was accepted"
        );
    }
}

/// An adversarial record count must be refused against the bytes actually
/// remaining, before the loop runs.
#[test]
fn an_adversarial_record_count_is_bounded_against_the_chunk() {
    let mut chunk = header(SECTION_FLAG_TABLE_2E, 1, 0);
    chunk.extend(prologue(u32::MAX));
    chunk.extend(quiet_2e_record());
    assert!(matches!(
        locate_geoset_array(&chunk, 0).unwrap_err(),
        GeometryChunkError::Cursor(_)
    ));

    let mut chunk = header(SECTION_FLAG_TABLE_30, 1, u16::MAX);
    chunk.extend(record_30(1, 1));
    assert!(matches!(
        locate_geoset_array(&chunk, 0).unwrap_err(),
        GeometryChunkError::Cursor(_)
    ));
}

#[test]
fn arbitrary_bytes_never_panic() {
    for seed in 0..512u32 {
        let mut bytes = Vec::new();
        let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        for _ in 0..(MIN_CHUNK_LEN * 3) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bytes.push(u8::try_from(state >> 24).unwrap_or(0));
        }
        // Make the version word valid often enough to reach the sections.
        bytes[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
        for flags in [0u8, 0x20, 0x80, 0xA0, 0xFF] {
            bytes[0x08] = flags;
            if let Ok(found) = locate_geoset_array(&bytes, 0) {
                assert!(found.offset() <= bytes.len());
                assert_eq!(found.bytes().len(), bytes.len() - found.offset());
                let _ = found.geosets().map(Iterator::count);
            }
        }
    }
}
