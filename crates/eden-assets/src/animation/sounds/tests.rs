//! Tests for the deformer and sound sections and the sound add.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test scaffolding builds small fixtures from literals"
)]

use std::borrow::Cow;

use eden_core::Cursor;

use super::{
    ANY_SEQUENCE_SOUND, SOUND_RECORD_LEN, SoundSection, add_sounds, read_deformers, read_sounds,
};

/// Expanded sequence records with these ids, in this order.
fn sequences(ids: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &id in ids {
        let mut r = [0u8; 23];
        r[1..5].copy_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&r);
    }
    out
}

/// One 21-byte sound record.
fn sound(time: u32, hash: u32, variant: u16, byte: u8, word: u32, halves: [u16; 3]) -> Vec<u8> {
    let mut r = time.to_le_bytes().to_vec();
    r.extend_from_slice(&hash.to_le_bytes());
    r.extend_from_slice(&variant.to_le_bytes());
    r.push(byte);
    r.extend_from_slice(&word.to_le_bytes());
    for h in halves {
        r.extend_from_slice(&h.to_le_bytes());
    }
    assert_eq!(r.len(), SOUND_RECORD_LEN);
    r
}

/// **the sound add**: each record filed under the index of the sequence it
/// names (plus its variant), the special hash under `0x1_0000`, a missing
/// one dropped, then sorted by (index, signed time) and split into an index
/// run and an 18-byte run, followed by the second table verbatim.
///
/// Fails on a writer that keeps the records in source order, that sorts time
/// unsigned (the `-1` record would sort last), that ignores the variant, or
/// that interleaves index and payload.
#[test]
fn add_sounds_files_sorts_and_splits() {
    let seqs = sequences(&[10, 20, 20, 30]);
    let mut records = Vec::new();
    records.extend(sound(5, 30, 0, 1, 0xA, [1, 2, 3])); // -> index 3
    records.extend(sound(7, 20, 1, 2, 0xB, [4, 5, 6])); // -> index 1 + 1
    records.extend(sound(u32::MAX, 20, 1, 3, 0xC, [7, 8, 9])); // time -1: sorts first
    records.extend(sound(9, 99, 0, 4, 0xD, [0; 3])); // missing: dropped
    records.extend(sound(9, ANY_SEQUENCE_SOUND, 0, 5, 0xE, [0; 3]));
    let section = SoundSection {
        records: Cow::Owned(records),
        extra: &[0x77; 12],
    };
    let mut out = Vec::new();
    let report = add_sounds(&seqs, 4, Some(&section), &mut out);
    assert_eq!((report.placed, report.missing), (4, 1));
    let words: Vec<u32> = out[..16]
        .chunks(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    assert_eq!(words, [2, 2, 3, 0x1_0000]);
    let payload = &out[16..16 + 4 * 18];
    assert_eq!(&payload[..4], &u32::MAX.to_le_bytes(), "time -1 first");
    assert_eq!(&payload[4..8], &3u32.to_le_bytes(), "the byte widened");
    assert_eq!(&payload[18..22], &7u32.to_le_bytes());
    assert_eq!(
        &payload[54..58],
        &0u32.to_le_bytes(),
        "the special sound's time is 0"
    );
    assert_eq!(&out[16 + 72..], &[0x77; 12]);
}

/// No sequences at all: only the special hash is placed.
#[test]
fn with_no_sequences_only_the_special_sound_is_placed() {
    let mut records = sound(1, 5, 0, 0, 0, [0; 3]);
    records.extend(sound(1, ANY_SEQUENCE_SOUND, 0, 0, 0, [0; 3]));
    let section = SoundSection {
        records: Cow::Owned(records),
        extra: &[],
    };
    let mut out = Vec::new();
    let report = add_sounds(&[], 0, Some(&section), &mut out);
    assert_eq!((report.placed, report.missing), (1, 1));
    assert_eq!(&out[..4], &0x1_0000u32.to_le_bytes());
}

/// A wide section is borrowed as is; every truncation of either form is
/// refused rather than panicked on.
#[test]
fn sound_sections_read_both_forms_and_refuse_truncation() {
    let mut wide = (1u32 | 0x1_0000).to_le_bytes().to_vec();
    wide.extend_from_slice(&0u32.to_le_bytes());
    wide.extend(sound(1, 2, 3, 4, 5, [6, 7, 8]));
    let s = read_sounds(&mut Cursor::new(&wide)).unwrap();
    assert!(matches!(s.records, Cow::Borrowed(_)));
    assert_eq!(s.record_count(), 1);
    for cut in 0..wide.len() {
        assert!(
            read_sounds(&mut Cursor::new(&wide[..cut])).is_err(),
            "cut {cut}"
        );
    }
}

/// A deformer record's length is its 16-byte head plus four bytes per key.
#[test]
fn a_deformer_record_is_sized_by_its_key_count() {
    let mut bytes = 2u32.to_le_bytes().to_vec();
    for k in [0u32, 3] {
        for w in [0u32, 1, 2, k] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.resize(bytes.len() + 4 * k as usize, 0xAB);
    }
    let mut cur = Cursor::new(&bytes);
    let d = read_deformers(&mut cur).unwrap();
    assert_eq!(d.count, 2);
    assert_eq!(d.records.len(), 16 + 16 + 12);
    assert!(cur.is_empty());
    for cut in 0..bytes.len() {
        assert!(
            read_deformers(&mut Cursor::new(&bytes[..cut])).is_err(),
            "cut {cut}"
        );
    }
}
