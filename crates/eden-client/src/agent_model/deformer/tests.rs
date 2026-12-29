//! The deformer runtime on a bone-less synthetic skeleton.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test fixtures over literal bytes"
)]

use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION, Skeleton};

use super::{
    CHAR_DEFORMER_FROZEN, CHAR_DEFORMER_RUNS, DEFORMER_FLAG_KEEP_TIME, Deformers,
    LIP_SYNC_DEFORMER, LIP_SYNC_FLAGS, sequence_by_id,
};

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..][..4].copy_from_slice(&v.to_le_bytes());
}

/// A `0x0FA1` chunk: `(id, start, end)` sequences (local, looping from their
/// start), then the `hdr+0x52` deformers `(sequence id, transform ids)`.
fn skeleton_bytes(rows: &[(u32, i32, i32)], deformers: &[(u32, &[u32])]) -> Vec<u8> {
    let mut c = vec![0u8; SKELETON_HEADER_LEN];
    put32(&mut c, 0x00, SKELETON_VERSION);
    put32(&mut c, 0x18, u32::try_from(rows.len()).unwrap());
    c[0x52..0x54].copy_from_slice(&u16::try_from(deformers.len()).unwrap().to_le_bytes());
    for &(id, start, end) in rows {
        c.push(0);
        c.extend_from_slice(&id.to_le_bytes());
        c.extend_from_slice(&start.to_le_bytes());
        c.extend_from_slice(&end.to_le_bytes());
        c.extend_from_slice(&[0, 0]);
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&0.0f32.to_le_bytes());
    }
    for &(sequence, transforms) in deformers {
        for w in [0, sequence, 0, u32::try_from(transforms.len()).unwrap()] {
            c.extend_from_slice(&w.to_le_bytes());
        }
        for t in transforms {
            c.extend_from_slice(&t.to_le_bytes());
        }
    }
    c
}

const START: i32 = 100_000;
const END: i32 = 200_000;

/// Sequence 0 (id 5), 1 and 2 (both the lip deformer: the first is the
/// one found), 3 (id 9, no record); the lip record moves transforms 3 and 1.
fn fixture() -> Vec<u8> {
    skeleton_bytes(
        &[
            (5, 0, 50_000),
            (LIP_SYNC_DEFORMER, START, END),
            (LIP_SYNC_DEFORMER, 300_000, 400_000),
            (0x9999_9999, 0, 10_000),
        ],
        &[(LIP_SYNC_DEFORMER, &[3, 1])],
    )
}

/// The lookup is the table's lower bound by id: the first of two equal ids;
/// an absent id finds nothing. Catches a search that takes the last match or a
/// near id.
#[test]
fn a_deformer_sequence_is_the_first_of_its_id() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    assert_eq!(s.deformers().len(), 1);
    assert_eq!(sequence_by_id(&s, LIP_SYNC_DEFORMER), Some(1));
    assert_eq!(sequence_by_id(&s, 5), Some(0));
    assert_eq!(sequence_by_id(&s, 6), None);
}

/// Adding a deformer: one entry per listed transform (id − 1), sorted, at the
/// sequence's start, the weight clamped; a re-add changes the flags and resets
/// the time unless `0x10`; a sequence with no record adds nothing. Catches
/// 1-based transforms, an unsorted array, a doubled add.
#[test]
fn an_add_lists_each_transform_once_at_the_start() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut d = Deformers::default();
    assert!(d.add(&s, &s, 1, 3.0, LIP_SYNC_FLAGS));
    let got: Vec<(usize, i32, f32)> = d
        .entries()
        .iter()
        .map(|e| (e.transform, e.play.tick(), e.weight))
        .collect();
    assert_eq!(got, [(0, START, 1.0), (2, START, 1.0)]);
    d.offset(1, 0.5);
    assert!(d.add(&s, &s, 1, 1.0, DEFORMER_FLAG_KEEP_TIME));
    assert_eq!(d.entries().len(), 2, "no second set");
    assert_eq!(d.entries()[0].play.tick(), START + 50_000, "kept");
    assert!(d.add(&s, &s, 1, 1.0, CHAR_DEFORMER_FROZEN));
    assert_eq!(d.entries()[0].play.tick(), START, "reset");
    assert_eq!(d.entries()[0].flags, CHAR_DEFORMER_FROZEN);
    assert!(!d.add(&s, &s, 3, 1.0, 0), "no record");
    d.remove(1);
    assert!(d.is_empty());
}

/// Setting the offset: `start + (int)(f · span)`, `f` clamped to `[0, 1]`.
/// Catches an unclamped offset or a rounded product.
#[test]
fn an_offset_places_the_time_in_the_window() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut d = Deformers::default();
    d.add(&s, &s, 1, 1.0, LIP_SYNC_FLAGS);
    for (f, want) in [
        (0.4, START + 40_000),
        (-1.0, START),
        (2.0, END),
        (0.25, START + 25_000),
    ] {
        d.offset(1, f);
        assert_eq!(d.entries()[0].play.tick(), want, "{f}");
    }
}

/// The time advance's loop: a frozen deformer (statement 55) holds, a running
/// one-shot (58) goes at its end, a looping one (lip sync) wraps and stays.
/// Catches a frozen deformer that moves or a finished one that stays.
#[test]
fn advancing_keeps_frozen_and_looping_deformers_and_drops_a_finished_one() {
    let bytes = fixture();
    let s = Skeleton::parse(&bytes).unwrap();
    let mut frozen = Deformers::default();
    frozen.add(&s, &s, 1, 1.0, CHAR_DEFORMER_FROZEN);
    frozen.advance(500_000);
    assert_eq!(frozen.entries()[0].play.tick(), START);
    let mut runs = Deformers::default();
    runs.add(&s, &s, 1, 1.0, CHAR_DEFORMER_RUNS);
    runs.advance(50_000);
    assert_eq!(runs.entries().len(), 2);
    runs.advance(50_000);
    assert!(runs.is_empty(), "the one-shot ended");
    let mut lip = Deformers::default();
    lip.add(&s, &s, 1, 1.0, LIP_SYNC_FLAGS);
    lip.advance(150_000);
    assert_eq!(lip.entries()[0].play.tick(), START + 50_000, "wrapped");
}
