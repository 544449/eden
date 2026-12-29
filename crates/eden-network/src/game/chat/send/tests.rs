//! `CtoS 100` bytes against its descriptor, offline (no socket anywhere).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use super::{CHAT_SEND_TEXT_UNITS, CTOS_CHAT_SEND, encode_chat_send};
use crate::game::ctos::split_ctos;
use crate::game::error::GameEncodeError;

#[test]
fn the_wire_is_opcode_agent_then_a_counted_wstr() {
    let text: Vec<u16> = "!hi".encode_utf16().collect();
    let bytes = encode_chat_send(0x0102_0304, &text, false).unwrap();
    assert_eq!(CTOS_CHAT_SEND, 100);
    assert_eq!(
        bytes,
        [
            0x64, 0x00, // opcode 100
            0x04, 0x03, 0x02, 0x01, // agent id
            0x03, 0x00, // three units
            0x21, 0x00, 0x68, 0x00, 0x69, 0x00, // "!hi"
        ]
    );
    // The provenance bit rides the opcode word only.
    let marked = encode_chat_send(0, &text, true).unwrap();
    assert_eq!(&marked[..2], &[0x64, 0x80]);
    // The server-side measure finds the whole message.
    assert_eq!(split_ctos(&bytes).unwrap(), Some((100, bytes.len())));
}

#[test]
fn the_text_must_be_shorter_than_138_units() {
    let fits = vec![0x41_u16; CHAT_SEND_TEXT_UNITS - 1];
    assert_eq!(
        encode_chat_send(0, &fits, false).unwrap().len(),
        2 + 4 + 2 + 2 * fits.len()
    );
    let over = vec![0x41_u16; CHAT_SEND_TEXT_UNITS];
    assert!(matches!(
        encode_chat_send(0, &over, false),
        Err(GameEncodeError::StringOverBound { .. })
    ));
    assert!(
        encode_chat_send(0, &[], false).is_ok(),
        "an empty field is well-formed"
    );
}
