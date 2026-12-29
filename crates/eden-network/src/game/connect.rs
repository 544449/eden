//! The game connection's opening moves: the 64-byte connect header, the two
//! pre-encryption raw frames, and where the cleartext ends.
//!
//! Nothing else in [`super`] can be reached without these — the codec runs
//! only once the connection is established, and everything after the server's
//! key frame is RC4.
//!
//! # The three stages
//!
//! ```text
//! connect payload   GameConnectHeader, 64 bytes, magic 0x000C0500
//!    |                                                cleartext
//! CtoS raw frame    { 0x00, L+2, A[L] }  -- the client's DH public
//!    |                                                cleartext
//! StoC raw frame    { code, 0x16, E[20] } -- the masked RC4 key
//!    |                                        <-- mode becomes 2
//! everything else   RC4, then message framing
//! ```
//!
//! **The cleartext ends at the server's `0x16` frame.** Once the two RC4 contexts are keyed from
//! it, every byte from there on is enciphered: there is no unencrypted path out after it.
//!
//! # This module frames; it does not key
//!
//! The Diffie-Hellman agreement, the key whitening and the two RC4 contexts
//! are **not here**. `eden-account`'s
//! `crypto` module is where the account link's equivalent lives, and the
//! reasons for the split are the same: key material is a redaction category of
//! its own, and a module that frames bytes should not be able to hold a key.
//! [`RawFrame::ServerKey`] hands the 20 masked bytes straight back out without
//! interpreting them.
//!
//! # Redaction
//!
//! [`GameConnectHeader`] carries the account and character GUIDs, which are
//! **personal data**: `crates/eden-account/src/lib.rs` holds the canonical
//! table of what is redacted and why, and it is cited rather than restated
//! here. What this module adds is the observation that those two fields reach
//! the wire *in cleartext*, before any cipher exists — so a `Debug` that
//! printed them would put them in a log line that nothing else in the pipeline
//! would have protected. [`GameConnectHeader`]'s `Debug` prints neither.
//!
//! # The connect header
//!
//! `GameConnectHeader` is the client's game connect header: the literal `0xc0500` followed by the
//! build id and the program id, `0x40` bytes in all. Source: Headquarter's
//! `GAME_CMSG_VERSION_HEADER (0xC0500)` and its struct (`code/client/network.c`).

use core::fmt;

use eden_core::Cursor;

use crate::game::error::GameDecodeError;

/// `AuthConnectHeader`'s game-server sibling: magic `0x000C0500`.
///
/// The auth connection sends `0x000C0400` in sixteen bytes; the game
/// connection sends this in sixty-four. The build id is asserted **twice** on
/// each connection — once here in the clear, and again inside the encrypted
/// channel — which is worth knowing before assuming one of them is optional.
pub const GAME_CONNECT_MAGIC: u32 = 0x000C_0500;

/// The client's program id: `1`, the game.
pub const PROGRAM_ID: u32 = 1;

/// The connect header's exact size on the wire.
pub const GAME_CONNECT_HEADER_LEN: usize = 64;

/// The header the client sends on connecting, before any protocol message and
/// before the key exchange.
///
/// Field order and widths are as on the wire. The meaning of the two `unknown`
/// dwords is not known.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GameConnectHeader {
    /// The build id. Changes with every live patch. It is runtime configuration, never
    /// a constant compiled into Eden.
    pub build_id: u32,
    /// Join parameter.
    pub world_id: u32,
    /// The map to join. The same number `AtoC 9 GameServerInfo` carried.
    pub map_id: u32,
    /// Join parameter.
    pub player_hash: u32,
    /// The account GUID. **Personal data**, and in the clear on this wire.
    pub account_uuid: [u8; 16],
    /// The character GUID. **Personal data**, and in the clear on this wire.
    pub character_uuid: [u8; 16],
    /// Join parameter. Meaning unknown.
    pub unknown0: u32,
    /// Join parameter. Meaning unknown.
    pub unknown1: u32,
}

impl fmt::Debug for GameConnectHeader {
    /// Prints the build and the map; redacts the two GUIDs and the handoff's
    /// two values (`world_id`, `player_hash`), which present the player to
    /// the game server. `crates/eden-account/src/lib.rs`'s table is the
    /// authority on which fields are redacted and why.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameConnectHeader")
            .field("build_id", &self.build_id)
            .field("world_id", &"[redacted]")
            .field("map_id", &self.map_id)
            .field("player_hash", &"[redacted]")
            .field("account_uuid", &"[redacted account guid]")
            .field("character_uuid", &"[redacted character guid]")
            .finish_non_exhaustive()
    }
}

impl GameConnectHeader {
    /// Serialises the header, little-endian throughout.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; GAME_CONNECT_HEADER_LEN] {
        let mut out = [0u8; GAME_CONNECT_HEADER_LEN];
        let mut at = 0usize;
        let mut put = |bytes: &[u8]| {
            if let Some(slot) = out.get_mut(at..at.saturating_add(bytes.len())) {
                slot.copy_from_slice(bytes);
            }
            at = at.saturating_add(bytes.len());
        };
        put(&GAME_CONNECT_MAGIC.to_le_bytes());
        put(&self.build_id.to_le_bytes());
        put(&PROGRAM_ID.to_le_bytes());
        put(&self.world_id.to_le_bytes());
        put(&self.map_id.to_le_bytes());
        put(&self.player_hash.to_le_bytes());
        put(&self.account_uuid);
        put(&self.character_uuid);
        put(&self.unknown0.to_le_bytes());
        put(&self.unknown1.to_le_bytes());
        out
    }
}

/// A pre-encryption `Raw::` frame.
///
/// **This is the only place in the protocol where a length prefix frames a
/// message**, and it exists only before the crypt handshake completes.
/// Once the connection is keyed the byte stream is the only frame; see
/// [`super::stream`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum RawFrame<'a> {
    /// `{ 0x00, L+2, A[L] }` — the client's Diffie-Hellman public value,
    /// `L <= 0x40` (the client's limit).
    ClientPublic(&'a [u8]),
    /// `{ code, 0x16, E[20] }` — the server's masked RC4 key.
    ///
    /// The client requires `byte[1] == 0x16` exactly and does not check
    /// `byte[0]`. The twenty bytes are handed on unexamined: unmasking them is
    /// the crypto layer's business, not this one's.
    ServerKey([u8; 20]),
}

/// The frame header: `{ u8 code; u8 total_length }`.
///
/// **The length is a `u8`, not a `u16`.** A `u16` length inserts a stray zero byte and desynchronises the handshake.
pub const RAW_FRAME_HEADER_LEN: usize = 2;

/// The server key frame's total length, header included.
pub const SERVER_KEY_FRAME_LEN: u8 = 0x16;

impl RawFrame<'_> {
    /// Serialises the frame: `{ u8 code; u8 total_length; payload }`.
    ///
    /// # Errors
    ///
    /// [`GameDecodeError::MalformedFormat`] if a [`Self::ClientPublic`] is
    /// longer than the `0x40` bytes the client allows. The decode error type is
    /// reused deliberately: this is a framing fault, not a message-encoding
    /// fault, and inventing a third error type for one function would be worse
    /// than borrowing one.
    pub fn to_bytes(&self) -> Result<Vec<u8>, GameDecodeError> {
        let payload: &[u8] = match self {
            Self::ClientPublic(public) => public,
            Self::ServerKey(key) => key,
        };
        let total = payload
            .len()
            .checked_add(RAW_FRAME_HEADER_LEN)
            .filter(|&n| n <= 0x42)
            .ok_or(GameDecodeError::MalformedFormat {
                index: 0,
                descriptor: 0,
            })?;
        let mut out = Vec::with_capacity(total);
        // The client sends `{ u8 type = 0x00, u8 L + 2, u8 A[L] }`.
        out.push(0x00);
        // `L + 2`, ONE byte. 66 when `L == 64`. A `u16` here inserts a stray
        // zero byte and desynchronises the handshake.
        out.push(u8::try_from(total).unwrap_or(u8::MAX));
        out.extend_from_slice(payload);
        Ok(out)
    }
}

/// Decodes one raw frame from the front of `cursor`.
///
/// A frame needs its two header bytes and all the bytes it declares, and a
/// code of 0..=2; frames follow back to back.
///
/// **While the connection waits for its key, any received raw frame is treated
/// as the key frame**, which is why this returns [`RawFrame::ServerKey`] for
/// any code whose length byte is `0x16`.
///
/// # Errors
///
/// - [`GameDecodeError::Cursor`] — fewer bytes than the header, or than the
///   length byte declares. *Need more*, as everywhere else here.
/// - [`GameDecodeError::MalformedFormat`] — a length byte below the two-byte
///   header, a code above 2, or a length other than `0x16` on an inbound
///   frame.
pub fn decode_raw_frame<'a>(cursor: &mut Cursor<'a>) -> Result<RawFrame<'a>, GameDecodeError> {
    let malformed = GameDecodeError::MalformedFormat {
        index: 0,
        descriptor: 0,
    };
    // Peek both header bytes before consuming anything, so a truncated frame
    // leaves the cursor where a retry can start.
    let mut peek = cursor.clone();
    let code = peek.u8()?;
    let total = peek.u8()?;
    if code > 2 || usize::from(total) < RAW_FRAME_HEADER_LEN {
        return Err(malformed);
    }
    if total != SERVER_KEY_FRAME_LEN {
        // The client accepts exactly one inbound raw frame shape: a 22-byte
        // total carrying a 20-byte payload. The client does not check
        // `byte[0]`, and neither does this.
        return Err(malformed);
    }
    let mut frame = cursor.clone();
    frame.skip(RAW_FRAME_HEADER_LEN)?;
    let key = frame.array::<20>()?;
    // Only now commit: the payload is fully present.
    cursor.skip(usize::from(total))?;
    Ok(RawFrame::ServerKey(key))
}

#[cfg(test)]
mod tests {
    use super::{
        GAME_CONNECT_HEADER_LEN, GAME_CONNECT_MAGIC, GameConnectHeader, RawFrame, decode_raw_frame,
    };
    use crate::game::build::BUILD_38833;
    use crate::game::error::GameDecodeError;
    use eden_core::Cursor;

    fn header() -> GameConnectHeader {
        GameConnectHeader {
            build_id: BUILD_38833,
            world_id: 0x0102_0304,
            map_id: 449,
            player_hash: 0xdead_beef,
            account_uuid: [0x11; 16],
            character_uuid: [0x22; 16],
            unknown0: 0,
            unknown1: 0,
        }
    }

    /// Sixty-four bytes, the magic first, the build id second, the program id
    /// third -- the order the client writes them in.
    #[test]
    fn the_connect_header_is_64_bytes_with_the_game_magic() {
        let bytes = header().to_bytes();
        assert_eq!(bytes.len(), GAME_CONNECT_HEADER_LEN);
        assert_eq!(
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            GAME_CONNECT_MAGIC
        );
        assert_ne!(
            GAME_CONNECT_MAGIC, 0x000C_0400,
            "0x000C0400 is the AUTH header; using it here connects to nothing"
        );
        assert_eq!(
            u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            BUILD_38833
        );
        assert_eq!(
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            1
        );
        assert_eq!(&bytes[24..40], &[0x11; 16], "account guid");
        assert_eq!(&bytes[40..56], &[0x22; 16], "character guid");
    }

    /// The two GUIDs and the handoff's two values cross this wire in the
    /// clear, so a `Debug` that printed them would put them in a log line
    /// nothing else would protect.
    #[test]
    fn the_connect_headers_debug_redacts_the_guids_and_the_handoff() {
        let printed = format!("{:?}", header());
        assert!(!printed.contains("16909060"), "world_id: {printed}");
        assert!(!printed.contains("3735928559"), "player_hash: {printed}");
        assert!(!printed.contains("17, 17"), "{printed}");
        assert!(!printed.contains("34, 34"), "{printed}");
        assert!(printed.contains("[redacted account guid]"));
        assert!(printed.contains("[redacted character guid]"));
        // The map is not identity and stays readable.
        assert!(printed.contains("449"));
    }

    /// A 64-byte public value frames to 66 bytes with a **one-byte** length.
    /// A `u16` length inserts a stray zero byte and
    /// desynchronises the handshake.
    #[test]
    fn the_client_public_frame_carries_a_single_byte_length() {
        let frame = RawFrame::ClientPublic(&[0xAB; 64])
            .to_bytes()
            .expect("64 <= 0x40");
        assert_eq!(frame.len(), 66);
        assert_eq!(frame[0], 0x00);
        assert_eq!(frame[1], 66, "L + 2, as one byte");
        assert!(
            RawFrame::ClientPublic(&[0u8; 65]).to_bytes().is_err(),
            "the public value is at most 64 bytes"
        );
    }

    #[test]
    fn the_server_key_frame_is_22_bytes_carrying_20() {
        let mut wire = vec![0x01, 0x16];
        wire.extend_from_slice(&[0x5A; 20]);
        let mut cursor = Cursor::new(&wire);
        assert_eq!(
            decode_raw_frame(&mut cursor).expect("a key frame"),
            RawFrame::ServerKey([0x5A; 20])
        );
        assert!(cursor.is_empty());

        // A truncated frame leaves the cursor untouched, so a driver retries
        // from the frame start once more bytes arrive.
        let mut cursor = Cursor::new(&wire[..10]);
        assert!(matches!(
            decode_raw_frame(&mut cursor),
            Err(GameDecodeError::Cursor(_))
        ));
        assert_eq!(cursor.position(), 0);

        // Any other declared length is refused: the client's key frame
        // requires `byte[1] == 0x16` exactly.
        for bad in [0x15u8, 0x17, 0x01, 0xff] {
            let mut wire = vec![0x00, bad];
            wire.extend_from_slice(&[0; 32]);
            assert!(matches!(
                decode_raw_frame(&mut Cursor::new(&wire)),
                Err(GameDecodeError::MalformedFormat { .. })
            ));
        }
        // Codes past 2 are refused.
        let mut wire = vec![0x03, 0x16];
        wire.extend_from_slice(&[0; 20]);
        assert!(matches!(
            decode_raw_frame(&mut Cursor::new(&wire)),
            Err(GameDecodeError::MalformedFormat { .. })
        ));
    }
}
