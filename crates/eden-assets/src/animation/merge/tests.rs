//! Tests for the additional-file walk and the sequence merge.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::integer_division,
    reason = "test scaffolding builds small fixtures from literals"
)]

use super::{
    AdditionalFile, AdditionalFiles, BloatError, Partial, Signature, Skipped, additional_names,
    client_sort, file_id_from_name, load_additional, merge, read_partial,
};

/// One expanded sequence record.
fn seq(skel: u8, id: u32, first: u8, last: u8) -> [u8; 23] {
    let mut r = [0u8; 23];
    r[0] = skel;
    r[1..5].copy_from_slice(&id.to_le_bytes());
    r[5..9].copy_from_slice(&(id * 10).to_le_bytes());
    r[9..13].copy_from_slice(&(id * 10 + 5).to_le_bytes());
    r[0x0D] = first;
    r[0x0E] = last;
    r[0x0F..0x13].copy_from_slice(&7u32.to_le_bytes());
    r[0x13..0x17].copy_from_slice(&0.5f32.to_le_bytes());
    r
}

/// A minimal expanded `0x0FA1`: header, no bones, events, sequences.
fn fa1(model: u32, vis: u32, events: &[(u32, u8)], seqs: &[[u8; 23]]) -> Vec<u8> {
    let mut out = vec![0u8; 0x58];
    out[0..4].copy_from_slice(&0x26u32.to_le_bytes());
    out[0x0C..0x10].copy_from_slice(&model.to_le_bytes());
    out[0x10..0x14].copy_from_slice(&vis.to_le_bytes());
    out[0x18..0x1C].copy_from_slice(&(seqs.len() as u32).to_le_bytes());
    out[0x3C..0x3E].copy_from_slice(&(events.len() as u16).to_le_bytes());
    for (t, _) in events {
        out.extend_from_slice(&t.to_le_bytes());
    }
    out.extend(events.iter().map(|(_, tag)| *tag));
    for s in seqs {
        out.extend_from_slice(s);
    }
    out
}

/// A `0x0BBD` payload naming `ids` in the id-encoded form.
fn names(ids: &[u32]) -> Vec<u8> {
    let mut out = 1u32.to_le_bytes().to_vec();
    out.extend_from_slice(&(ids.len() as u32).to_le_bytes());
    for &id in ids {
        let v = id + 0x00FF_00FF;
        let (a, b) = ((v % 0xFF00) as u16, (v / 0xFF00) as u16);
        for unit in [a, b, 0] {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    out
}

const BASE: Signature = Signature {
    model: 0xAAAA,
    vis: 0xBBBB,
    transforms: 0,
};

struct Files(Vec<(u32, AdditionalFile)>);

impl AdditionalFiles for Files {
    fn open(&mut self, file_id: u32, _depth: u8) -> Option<AdditionalFile> {
        self.0
            .iter()
            .find(|(id, _)| *id == file_id)
            .map(|(_, f)| f.clone())
    }
}

fn file(id: u32, skeleton: Vec<u8>, children: Option<&[u32]>) -> (u32, AdditionalFile) {
    (
        id,
        AdditionalFile {
            skeleton,
            names: children.map(names),
        },
    )
}

/// **Keys that tie keep the client's order, not a stable sort's.**
///
/// Fails on `sort_by`, which leaves `[a, b, c]` — the order that put `15018`'s
/// two `0x8985fc38` segments the wrong way round.
#[test]
fn equal_keys_come_out_in_the_clients_order() {
    let mut v = [(1, 'a'), (1, 'b'), (1, 'c')];
    client_sort(&mut v, |x, y| x.0 < y.0);
    assert_eq!(v.map(|(_, c)| c), ['b', 'a', 'c']);
}

/// The sort sorts: every length up to 64, reversed and scrambled inputs.
#[test]
fn client_sort_orders_every_input() {
    for n in 0..64u32 {
        for seed in 0..4u32 {
            let mut v: Vec<u32> = (0..n)
                .map(|i| (i * 7919 + seed * 31) % (n / 2 + 1))
                .collect();
            if seed == 0 {
                v.reverse();
            }
            let mut want = v.clone();
            want.sort_unstable();
            client_sort(&mut v, |a, b| a < b);
            assert_eq!(v, want, "n {n} seed {seed}");
        }
    }
}

/// The path-to-id conversion's encoding, and the names it refuses.
#[test]
fn an_id_encoded_name_decodes_and_a_path_does_not() {
    assert_eq!(file_id_from_name(&[0xCE25, 0x0100]), Some(52_518));
    assert_eq!(file_id_from_name(&[0xCE25, 0x0100, 0x0200]), Some(52_518));
    assert_eq!(
        file_id_from_name(&[u16::from(b'a'), 0x0100]),
        None,
        "a path"
    );
    assert_eq!(file_id_from_name(&[0xCE25, 0x0100, 0x0041]), None);
    assert_eq!(file_id_from_name(&[0xCE25, 0x0100, 0x0200, 0x0300]), None);
    for id in [1u32, 52_518, 0x00FE_0000] {
        let payload = names(&[id]);
        let parsed = additional_names(&payload).unwrap();
        assert_eq!(file_id_from_name(&parsed[0].units), Some(id), "{id}");
    }
}

/// The client's gate: version 1 and a non-zero count, else no names; a name
/// that runs off the table is refused.
#[test]
fn the_name_table_gate_and_its_truncation() {
    assert!(additional_names(&[]).unwrap().is_empty());
    let mut v2 = names(&[5]);
    v2[0] = 2;
    assert!(additional_names(&v2).unwrap().is_empty(), "version 2");
    let good = names(&[5, 6]);
    assert_eq!(additional_names(&good).unwrap().len(), 2);
    for cut in 9..good.len() {
        assert!(
            matches!(
                additional_names(&good[..cut]),
                Err(BloatError::AdditionalNames { .. })
            ),
            "cut {cut}"
        );
    }
}

/// **The merge**: own sequences sorted by id, a repeated id kept from the
/// lowest partial only, events copied from the kept sequence's own partial
/// and renumbered, the skeleton index in byte 0.
///
/// Fails on a merge that keeps the additional file's copy of a shared id, that
/// numbers events per partial rather than cumulatively, or that copies events
/// from partial 0 for every sequence.
#[test]
fn the_merge_sorts_dedupes_and_renumbers() {
    let base = Partial {
        skel_index: 0,
        sequences: seq(0, 5, 0, 2).to_vec(),
        event_count: 2,
        event_times: [100u32, 200].iter().flat_map(|t| t.to_le_bytes()).collect(),
        event_tags: vec![1, 2],
    };
    let mut extra_seqs = seq(0, 3, 1, 2).to_vec();
    extra_seqs.extend(seq(0, 5, 0, 1));
    extra_seqs.extend(seq(4, 9, 0, 0)); // not its own: ignored
    let extra = Partial {
        skel_index: 1,
        sequences: extra_seqs,
        event_count: 2,
        event_times: [300u32, 400].iter().flat_map(|t| t.to_le_bytes()).collect(),
        event_tags: vec![3, 4],
    };
    let m = merge(&[base, extra]).unwrap();
    assert_eq!(m.sequence_count, 2);
    let recs: Vec<&[u8]> = m.sequences.chunks(23).collect();
    assert_eq!(recs[0][0], 1, "id 3 comes from partial 1");
    assert_eq!(&recs[0][1..5], &3u32.to_le_bytes());
    assert_eq!((recs[0][0x0D], recs[0][0x0E]), (0, 1));
    assert_eq!(recs[1][0], 0, "id 5 is kept from partial 0");
    assert_eq!((recs[1][0x0D], recs[1][0x0E]), (1, 3), "renumbered");
    assert_eq!(m.event_count, 3);
    let times: Vec<u32> = m.events[..12]
        .chunks(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    assert_eq!(times, [400, 100, 200]);
    assert_eq!(&m.events[12..], &[4, 1, 2]);
}

/// **Two records of one partial sharing an id come out in the client's
/// quicksort order** — the tie `15018` has (`0x8985FC38` twice).
///
/// The base holds three segments of id 5 (`a`, `b`, `c`, events 0, 1, 2) and
/// the additional file one more (dropped: its partial is not the lowest). By
/// hand, the additional-sequence pass' sort of `[a, b, c, d]` swaps the
/// middle (`c`) to the front as pivot and both scans step over its equals, so
/// it ends `[c, b, a, d]`.
///
/// Fails on `sort_by_key` (or any stable sort) in place of `client_sort`, which
/// keeps `[a, b, c]` — the mutant that otherwise only the `#[ignore]`d retail
/// census catches.
#[test]
fn a_tie_inside_one_partial_keeps_the_clients_order() {
    let at = |start: u32, first: u8| {
        let mut r = seq(0, 5, first, first + 1);
        r[5..9].copy_from_slice(&start.to_le_bytes());
        r
    };
    let mut base_seqs = at(10, 0).to_vec(); // a
    base_seqs.extend(at(20, 1)); // b
    base_seqs.extend(at(30, 2)); // c
    let base = Partial {
        skel_index: 0,
        sequences: base_seqs,
        event_count: 3,
        event_times: [100u32, 200, 300]
            .iter()
            .flat_map(|t| t.to_le_bytes())
            .collect(),
        event_tags: vec![1, 2, 3],
    };
    let extra = Partial {
        skel_index: 1,
        sequences: seq(0, 5, 0, 0).to_vec(), // d: same id, higher partial
        ..Partial::default()
    };
    let m = merge(&[base, extra]).unwrap();
    assert_eq!(m.sequence_count, 3, "d is dropped");
    let starts: Vec<u32> = m
        .sequences
        .chunks(23)
        .map(|r| u32::from_le_bytes(r[5..9].try_into().unwrap()))
        .collect();
    assert_eq!(
        starts,
        [30, 20, 10],
        "c, b, a — not a stable sort's a, b, c"
    );
    let times: Vec<u32> = m.events[..12]
        .chunks(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    assert_eq!(times, [300, 200, 100], "events follow their sequences");
}

/// Where the client aborts, the merge refuses.
#[test]
fn the_merge_refuses_what_the_client_asserts_on() {
    let zero = Partial {
        sequences: seq(0, 0, 0, 0).to_vec(),
        ..Partial::default()
    };
    assert!(matches!(merge(&[zero]), Err(BloatError::Merge(_))));
    assert!(matches!(
        merge(&[Partial::default()]),
        Err(BloatError::Merge(_))
    ));
    let past = Partial {
        sequences: seq(0, 5, 0, 3).to_vec(),
        event_count: 2,
        event_times: vec![0; 8],
        event_tags: vec![0; 2],
        ..Partial::default()
    };
    assert!(
        matches!(merge(&[past]), Err(BloatError::Merge(_))),
        "Eden's bound"
    );
}

/// The partial walk lands on the end, or the file is not a partial.
#[test]
fn the_partial_walk_must_land_on_the_end() {
    let good = fa1(1, 2, &[(10, 1)], &[seq(0, 5, 0, 1)]);
    let (sig, p) = read_partial(&good).unwrap();
    assert_eq!((sig.model, sig.vis, sig.transforms), (1, 2, 0));
    assert_eq!((p.event_count, p.sequences.len()), (1, 23));
    let mut long = good.clone();
    long.push(0);
    assert!(read_partial(&long).is_none(), "a trailing byte");
    for cut in 0..good.len() {
        assert!(read_partial(&good[..cut]).is_none(), "cut {cut}");
    }
}

/// **the additional animation-file load**: accepted files in depth-first order
/// with their indices, the rest skipped with a reason, `0x0FA8` the
/// accepted names only.
///
/// Fails on a walk that accepts a file whose signature differs, that visits a
/// child before its parent, or that writes a skipped name into `0x0FA8`.
#[test]
fn additional_files_are_accepted_depth_first_and_skipped_with_a_reason() {
    let ok = |id| fa1(BASE.model, BASE.vis, &[], &[seq(0, id, 0, 0)]);
    let mut files = Files(vec![
        file(10, ok(10), Some(&[12])),
        file(11, fa1(0xDEAD, BASE.vis, &[], &[seq(0, 1, 0, 0)]), None),
        file(12, ok(12), None),
        file(13, vec![0; 3], None),
    ]);
    let loaded = load_additional(&names(&[10, 11, 13, 14]), BASE, &mut files);
    let order: Vec<u32> = loaded.partials.iter().map(|p| p.skel_index).collect();
    assert_eq!(order, [1, 2]);
    let first_ids: Vec<u8> = loaded.partials.iter().map(|p| p.sequences[1]).collect();
    assert_eq!(first_ids, [10, 12], "the child follows its parent");
    assert_eq!(
        loaded.skipped,
        [
            Skipped::Differs(11),
            Skipped::Malformed(13),
            Skipped::Unavailable(14)
        ]
    );
    let mut want = 2u32.to_le_bytes().to_vec();
    want.extend_from_slice(&names(&[10])[8..]);
    want.extend_from_slice(&names(&[12])[8..]);
    assert_eq!(loaded.table, want);
}

/// A file that names itself stops at the depth bound instead of recursing
/// forever — the client has no bound.
#[test]
fn a_cycle_stops_at_the_depth_bound() {
    let own = fa1(BASE.model, BASE.vis, &[], &[seq(0, 1, 0, 0)]);
    let mut files = Files(vec![file(10, own, Some(&[10]))]);
    let loaded = load_additional(&names(&[10]), BASE, &mut files);
    assert_eq!(loaded.accepted(), usize::from(super::MAX_DEPTH));
    assert_eq!(loaded.skipped, [Skipped::Bound(10)]);
}

/// A table that runs off its end keeps the names before the break and says
/// where it broke; the file's own animation is not lost over it.
#[test]
fn a_broken_table_keeps_the_names_before_the_break() {
    let own = fa1(BASE.model, BASE.vis, &[], &[seq(0, 1, 0, 0)]);
    let mut files = Files(vec![file(10, own, None)]);
    let mut table = names(&[10, 11]);
    table.truncate(table.len() - 1);
    let loaded = load_additional(&table, BASE, &mut files);
    assert_eq!(loaded.accepted(), 1);
    assert_eq!(loaded.skipped, [Skipped::Truncated(14)]);
}
