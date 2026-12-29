use super::super::{CharacterSheet, SkillsWindowCommand};
use crate::skill::SkillData;

const AGENT: u32 = 7;
/// Profession 1's first attribute (row 0 of the test table).
const ATTR: u8 = 0;

fn data() -> SkillData {
    SkillData::with_attribute_rows(Vec::new(), vec![(1, 0), (1, 0)])
}

/// A served sheet: 10 free points, `ATTR` at rank 2.
fn served(data: &SkillData) -> CharacterSheet {
    let mut s = CharacterSheet::mock(data, AGENT, 1, 0);
    s.serve_init(10, 30);
    s.serve_attribs(&[u32::from(ATTR)], &[2], &[2]);
    s
}

fn sequence(c: Option<SkillsWindowCommand>) -> u32 {
    match c {
        Some(
            SkillsWindowCommand::AttribInc { sequence, .. }
            | SkillsWindowCommand::AttribDec { sequence, .. },
        ) => sequence,
        other => panic!("not an attribute change: {other:?}"),
    }
}

/// The server's `59` / `56` and the `54` in either order leave the
/// same sheet (the updates re-derive over the pending change, the ack takes it out). Between
/// the click and the ack the raised rank and the spent points show; a `59` first shows the
/// server's rank with the change on top until the ack. Fails when the orders end apart, or
/// the ack leaves the change in.
#[test]
fn the_server_values_and_the_ack_commute() {
    let data = data();
    let cost = super::super::points_inc(2).expect("rank 2's cost");
    let mut before = served(&data);
    let seq = sequence(before.raise(&data, ATTR));
    assert_eq!((before.level(ATTR), before.avail()), (3, 10 - cost));
    let mut after = before.clone();

    // The server's values, then the ack.
    before.serve_attrib(ATTR, 3, 3);
    before.serve_points(10 - cost, false);
    assert_eq!(
        before.level(ATTR),
        4,
        "the server's 3 with the change on top"
    );
    assert!(before.attrib_ack(seq));

    // The ack, then the server's values.
    assert!(after.attrib_ack(seq));
    assert_eq!(
        (after.level(ATTR), after.avail()),
        (2, 10),
        "the old values"
    );
    after.serve_attrib(ATTR, 3, 3);
    after.serve_points(10 - cost, false);

    assert_eq!(before, after);
    assert_eq!((before.level(ATTR), before.avail()), (3, 10 - cost));
    assert_eq!(before.attrib_mods.pending().count(), 0);
}

/// Sequences as `AttribInc` takes them: acked before the next, every change is
/// 0; unacked, 0, 1, 2; the last freed is reused first; an ack for another than
/// the oldest changes nothing; `58` drops every pending change (its effect out,
/// its sequence freed); `55` and `248` start afresh. Fails on a constant id, a
/// FIFO free list, an ack out of order taking effect, or `58` keeping a change.
#[test]
fn sequences_follow_the_attribute_changes() {
    let data = data();
    let mut s = served(&data);
    // Rank 3: three lowers in a row need three bought ranks (at rank 0
    // `AttribDec` has nothing to lower).
    s.serve_attrib(ATTR, 3, 3);
    let a = sequence(s.raise(&data, ATTR));
    assert!(s.attrib_ack(a));
    let b = sequence(s.lower(&data, ATTR));
    assert!(s.attrib_ack(b));
    assert_eq!((a, b), (0, 0));
    let seqs: Vec<u32> = (0..3).map(|_| sequence(s.lower(&data, ATTR))).collect();
    assert_eq!(seqs, [0, 1, 2]);
    assert!(!s.attrib_ack(1), "not the oldest");
    assert!(s.attrib_ack(0));
    assert!(s.attrib_ack(1));
    assert_eq!(sequence(s.raise(&data, ATTR)), 1, "the last freed first");
    s.serve_attribs(&[u32::from(ATTR)], &[2], &[2]);
    assert_eq!(s.attrib_mods.pending().count(), 0);
    assert_eq!((s.level(ATTR), s.avail()), (2, 10), "58's values alone");
    s.attrib_unreport();
    assert_eq!(sequence(s.raise(&data, ATTR)), 0);
    s.serve_init(10, 30);
    assert_eq!(s.attrib_mods.pending().count(), 0);
}
