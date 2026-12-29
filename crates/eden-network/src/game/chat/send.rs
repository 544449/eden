//! `CtoS 100`, the one chat send: `{u32 agent, wstr[138]
//! text}`, descriptor `[0x64, 0x10, 0x8a17]`.
//!
//! Sent by `GameSession::send_chat`: the chat
//! window's Enter on a session the user dialled (the live-dial gate still
//! applies). The text is the composed line, designator included. Its units
//! are content and go nowhere but the returned buffer.

use crate::game::ctos::send_format;
use crate::game::decode::Field;
use crate::game::encode::encode;
use crate::game::error::GameEncodeError;
use crate::game::opcode::CtosOpcode;

/// `CtoS 100` `GAME_CMSG_SEND_CHAT_MESSAGE`.
pub const CTOS_CHAT_SEND: u16 = CtosOpcode::SendText.code();

/// The text field's bound, `wstr[0x8a]`: fewer than 138 units on the wire
/// (the `0x8a17` descriptor; the client's bounded copy keeps 137 and
/// a NUL).
pub const CHAT_SEND_TEXT_UNITS: usize = 0x8a;

#[cfg(test)]
mod tests;

/// `CtoS 100` on the wire. `agent` is the manually selected agent for a `/`
/// command, else `0`.
///
/// # Errors
///
/// [`GameEncodeError::StringOverBound`] for a text of 138 units or more.
pub fn encode_chat_send(
    agent: u32,
    text: &[u16],
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let bytes: Vec<u8> = text.iter().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = Vec::new();
    encode(
        &mut out,
        CTOS_CHAT_SEND,
        send_format(CTOS_CHAT_SEND).unwrap_or(&[]),
        &[Field::Dword(agent), Field::Text(&bytes)],
        provenance,
    )?;
    Ok(out)
}
