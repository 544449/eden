//! The send table against itself: one row per opcode in order, a valid and
//! sized list on every registered row, and `find_send` refusing the holes.

use super::{MAX_SEND_OPCODE, SEND_TABLE, SendSource, find_send};
use crate::game::descriptor::{validate, wire_span};

/// Every row sits at its own opcode (so opcodes are unique and ascending),
/// and the table ends at [`MAX_SEND_OPCODE`].
#[test]
fn every_row_sits_at_its_opcode() {
    assert_eq!(usize::from(MAX_SEND_OPCODE) + 1, SEND_TABLE.len());
    for (index, row) in SEND_TABLE.iter().enumerate() {
        assert_eq!(usize::from(row.opcode), index, "CtoS {}", row.opcode);
        assert_eq!(
            row.is_registered(),
            !row.name().is_empty(),
            "CtoS {}",
            row.opcode
        );
        assert_eq!(
            row.is_registered(),
            row.source() != SendSource::Unregistered,
            "CtoS {}",
            row.opcode
        );
    }
}

/// The table's own invariants: a valid and sized list on every registered
/// row, `find_send` refusing holes and the past-the-end range, and the counts
/// (191 registered, holes 45/118/151, 13 without a sender).
#[test]
fn every_registered_row_is_valid_and_the_holes_are_refused() {
    let mut holes = Vec::new();
    let mut no_sender = 0usize;
    for row in &SEND_TABLE {
        if !row.is_registered() {
            holes.push(row.opcode);
            assert!(find_send(row.opcode).is_none());
            continue;
        }
        assert_eq!(usize::from(row.fmt_count()), row.fields().len() + 1);
        validate(row.fields()).unwrap_or_else(|e| panic!("CtoS {}: {e}", row.opcode));
        wire_span(row.fields()).unwrap_or_else(|e| panic!("CtoS {}: {e}", row.opcode));
        assert_eq!(find_send(row.opcode).map(|r| r.opcode), Some(row.opcode));
        if row.source() == SendSource::NoSender {
            no_sender += 1;
        }
    }
    assert_eq!(holes, [45, 118, 151]);
    assert_eq!(SEND_TABLE.len() - holes.len(), 191);
    assert_eq!(no_sender, 13);
    assert!(find_send(MAX_SEND_OPCODE + 1).is_none());
    assert!(find_send(u16::MAX).is_none());
}
