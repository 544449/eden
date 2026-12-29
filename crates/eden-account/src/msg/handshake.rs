//! The account link's cleartext prefix: the 16-byte connect header and the two
//! raw handshake frames that come before any key exists.
//!
//! [`crate::crypto`]'s "Framing" section rules these here: the frames are
//! readable in the clear, so they belong to the message layer and not to the
//! module that holds keys. [`crate::crypto::KeyExchange`] hands out the bytes of
//! `A` and takes the bytes of `E`; this module puts them on and takes them off
//! the wire.
//!
//! ```text
//! C -> A  AuthConnectHeader {0x000C0400, build id, program id, 4}   16 B   connect data
//! C -> A  raw frame {0x00, L+2, A[L]}                              66 B   connect accept
//! A -> C  raw frame {code, 0x16, E[20]}                            22 B   server key
//!    or   raw frame {2, len >= 6, u32 reason, ...}                        server error
//! ```
//!
//! In a raw frame `{u8 code, u8 length}`, `length` counts the whole frame and
//!   `code` is at most 2.
//!
//! # Which raw code is which (assumed)
//!
//! This module reads **code 2 as the error frame** and codes 0 and 1 as candidates for
//! the key frame, because Headquarter's `MSG_SERVER_SEED` is `{1, 22, seed[20]}`. The
//! client checks only `byte[1] == 0x16`, so a key frame's `byte[0]` is not checked here
//! either.
//!
//! **Why decode the error frame at all, when the client discards it.**
//! The client drops the `u32`; Eden surfaces it as [`ServerRawFrame::Refused`] so a version-gate
//! refusal with a reason is distinguishable from a reset. Receiving is not sending: this changes
//! nothing on the wire.
//!
//! # As a parser
//!
//! - **Minimum valid input:** 2 bytes to learn the frame's length; a key frame
//!   is exactly 22, an error frame at least 6.
//! - **Maximum allocation:** none. The largest frame is 255 bytes by
//!   construction of a `u8` length and nothing is copied except the 20-byte
//!   mask into a fixed array.
//! - **Truncation / unknown version / invalid offset:** truncation is
//!   [`HandshakeError::Truncated`] and leaves the cursor where it was, so a
//!   driver retries once more bytes arrive. There is no version field (the
//!   build id travels in the header, and only the server judges it) and no
//!   offsets. A code above 2, an error frame under 6 bytes, or any other frame
//!   whose length is not `0x16` is refused as the client refuses it, as soon
//!   as its two header bytes are there.

use eden_core::Cursor;

use crate::crypto::{DH_VALUE_LEN, SERVER_MASK_LEN};

/// `AuthConnectHeader.magic`.
pub const AUTH_CONNECT_MAGIC: u32 = 0x000C_0400;

/// The program id — `1`.
pub const PROGRAM_ID: u32 = 1;

/// The header's fourth word — `4`. Unnamed in every source.
pub const AUTH_CONNECT_TRAILER: u32 = 4;

/// The header's size on the wire.
pub const AUTH_CONNECT_HEADER_LEN: usize = 16;

/// `byte[0]` of the client-public frame.
pub const RAW_CLIENT_PUBLIC_CODE: u8 = 0x00;

/// `byte[1]` of the server's key frame: a 22-byte total, a 20-byte payload.
pub const RAW_SERVER_KEY_LEN: u8 = 0x16;

/// The raw code this module reads as the error frame. Assumed: see the module
/// docs.
pub const RAW_ERROR_CODE: u8 = 2;

/// The largest raw code the client accepts.
const RAW_MAX_CODE: u8 = 2;

/// The two-byte `{code, length}` header of every raw frame.
const RAW_HEADER_LEN: usize = 2;

/// The error frame's minimum: `hdr[1] >= 6`, a `u32` at `+2`.
const RAW_ERROR_MIN_LEN: u8 = 6;

/// The length of the client-public frame Eden sends: `{0x00, 66, A[64]}`.
pub const CLIENT_PUBLIC_FRAME_LEN: usize = DH_VALUE_LEN + RAW_HEADER_LEN;

/// The 16-byte connect header, little-endian, in the client's field order.
///
/// These are the first bytes the client writes on the connection; Eden's
/// driver sends them as its first write on `Connected`.
#[must_use]
pub fn auth_connect_header(build_id: u32) -> [u8; AUTH_CONNECT_HEADER_LEN] {
    let mut out = [0u8; AUTH_CONNECT_HEADER_LEN];
    for (slot, word) in out
        .as_chunks_mut::<{ size_of::<u32>() }>()
        .0
        .iter_mut()
        .zip([
            AUTH_CONNECT_MAGIC,
            build_id,
            PROGRAM_ID,
            AUTH_CONNECT_TRAILER,
        ])
    {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// The client-public frame `{0x00, L + 2, A[L]}` with `L = 64`.
///
/// **The length byte is a `u8`.** A `u16` inserts a stray zero and
/// desynchronises the handshake.
///
/// Retail sends `A`'s own byte length, which is 64 unless `A`'s top limbs are
/// zero; see [`crate::crypto::ClientPublic::as_le_bytes`].
#[must_use]
pub fn client_public_frame(public_le: &[u8; DH_VALUE_LEN]) -> [u8; CLIENT_PUBLIC_FRAME_LEN] {
    let mut out = [0u8; CLIENT_PUBLIC_FRAME_LEN];
    let (header, payload) = out.split_at_mut(RAW_HEADER_LEN);
    // 66 fits a u8; the constant is fixed-width by construction.
    header.copy_from_slice(&[
        RAW_CLIENT_PUBLIC_CODE,
        u8::try_from(CLIENT_PUBLIC_FRAME_LEN).unwrap_or(u8::MAX),
    ]);
    payload.copy_from_slice(public_le);
    out
}

/// One raw frame from the server, before encryption.
///
/// `Debug` is derived: the mask `E` is plaintext on the wire and is not
/// secret on its own, and the reason
/// code is a protocol integer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServerRawFrame {
    /// `{code, 0x16, E[20]}` — the masked RC4 key.
    Key {
        /// `byte[0]`, recorded rather than checked.
        code: u8,
        /// `E`.
        mask: [u8; SERVER_MASK_LEN],
    },
    /// `{2, len >= 6, u32 reason, ...}` — the server refused the handshake and
    /// said why. The client discards `reason`; Eden reports it.
    Refused {
        /// The `u32` at `+2`, little-endian. A network error code; no table of what
        /// the server sends here exists.
        reason: u32,
    },
}

/// Why the cleartext prefix could not be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HandshakeError {
    /// Fewer bytes than the frame needs. **Need more**, not malformed.
    #[error("the raw frame is incomplete")]
    Truncated,

    /// `code` above 2, which the client does not accept.
    #[error("raw frame code {code} is not one the client accepts")]
    UnknownCode {
        /// `byte[0]`.
        code: u8,
    },

    /// An error frame shorter than its `u32`, or any other frame whose length
    /// is not `0x16`.
    #[error("raw frame (code {code}) declared length {declared:#x}")]
    BadLength {
        /// `byte[0]`.
        code: u8,
        /// `byte[1]`.
        declared: u8,
    },
}

/// Decodes one server raw frame from the front of `cur`.
///
/// On [`HandshakeError::Truncated`] the cursor is untouched; on success it is
/// past exactly one frame, so bytes behind it — already ciphertext when the
/// frame was the key — stay for the caller.
///
/// # Errors
///
/// [`HandshakeError`], as the variants document.
pub fn decode_server_raw(cur: &mut Cursor<'_>) -> Result<ServerRawFrame, HandshakeError> {
    let mut peek = cur.clone();
    let (Ok(code), Ok(declared)) = (peek.u8(), peek.u8()) else {
        return Err(HandshakeError::Truncated);
    };
    if code > RAW_MAX_CODE {
        return Err(HandshakeError::UnknownCode { code });
    }
    // Before the wait for the rest: a wrong length is refused on the header,
    // not after as many more bytes as it claims.
    let fits = if code == RAW_ERROR_CODE {
        declared >= RAW_ERROR_MIN_LEN
    } else {
        declared == RAW_SERVER_KEY_LEN
    };
    if !fits {
        return Err(HandshakeError::BadLength { code, declared });
    }
    let mut frame = cur
        .window(cur.position(), usize::from(declared))
        .map_err(|_| HandshakeError::Truncated)?;
    frame
        .skip(RAW_HEADER_LEN)
        .map_err(|_| HandshakeError::Truncated)?;

    let decoded = if code == RAW_ERROR_CODE {
        ServerRawFrame::Refused {
            reason: frame.u32_le().map_err(|_| HandshakeError::Truncated)?,
        }
    } else {
        ServerRawFrame::Key {
            code,
            mask: frame
                .array::<SERVER_MASK_LEN>()
                .map_err(|_| HandshakeError::Truncated)?,
        }
    };
    // Only now commit: the whole frame is present.
    cur.skip(usize::from(declared))
        .map_err(|_| HandshakeError::Truncated)?;
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::{
        AUTH_CONNECT_HEADER_LEN, HandshakeError, ServerRawFrame, auth_connect_header,
        client_public_frame, decode_server_raw,
    };
    use eden_core::Cursor;

    /// The wire form:
    /// `00 04 0C 00 | <build LE> | 01 00 00 00 | 04 00 00 00`.
    #[test]
    fn the_connect_header_is_sixteen_bytes_exactly() {
        let bytes = auth_connect_header(38_849);
        assert_eq!(bytes.len(), AUTH_CONNECT_HEADER_LEN);
        assert_eq!(
            bytes,
            [
                0x00, 0x04, 0x0C, 0x00, 0xC1, 0x97, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00,
                0x00, 0x00
            ]
        );
    }

    /// The wire form: `00 42 <64 bytes>` — one length byte, 66.
    #[test]
    fn the_client_public_frame_has_a_one_byte_length_of_66() {
        let frame = client_public_frame(&[0xAB; 64]);
        assert_eq!(frame.len(), 66);
        assert_eq!(&frame[..2], &[0x00, 0x42]);
        assert_eq!(&frame[2..], &[0xAB; 64]);
    }

    #[test]
    fn a_key_frame_yields_its_mask_and_leaves_the_ciphertext_behind_it() {
        let mut wire = vec![0x01, 0x16];
        wire.extend_from_slice(&[0x5A; 20]);
        wire.extend_from_slice(&[0xEE, 0xEF]);
        let mut cur = Cursor::new(&wire);
        assert_eq!(
            decode_server_raw(&mut cur),
            Ok(ServerRawFrame::Key {
                code: 1,
                mask: [0x5A; 20]
            })
        );
        assert_eq!(cur.remaining(), 2, "the tail is the first ciphertext");
    }

    #[test]
    fn a_truncated_frame_is_need_more_and_consumes_nothing() {
        let mut wire = vec![0x01, 0x16];
        wire.extend_from_slice(&[0x5A; 20]);
        for cut in 0..wire.len() {
            let mut cur = Cursor::new(&wire[..cut]);
            assert_eq!(
                decode_server_raw(&mut cur),
                Err(HandshakeError::Truncated),
                "cut {cut}"
            );
            assert_eq!(cur.position(), 0, "cut {cut}");
        }
    }

    #[test]
    fn an_error_frame_reports_the_reason_the_client_would_discard() {
        let wire = [0x02, 0x06, 0x2A, 0x00, 0x00, 0x00];
        assert_eq!(
            decode_server_raw(&mut Cursor::new(&wire)),
            Ok(ServerRawFrame::Refused { reason: 42 })
        );
        // 6 is the client's own minimum.
        assert_eq!(
            decode_server_raw(&mut Cursor::new(&[0x02, 0x05, 0, 0, 0])),
            Err(HandshakeError::BadLength {
                code: 2,
                declared: 5
            })
        );
    }

    mod properties {
        use super::super::{HandshakeError, decode_server_raw};
        use eden_core::Cursor;

        quickcheck::quickcheck! {
            /// Whatever arrives before the key, the decoder does not panic, and
            /// a failure consumes nothing -- so a driver can wait for more
            /// bytes or tear down, and never resumes mid-frame.
            fn qc_the_raw_decoder_never_panics_and_fails_without_consuming(bytes: Vec<u8>) -> bool {
                let mut cur = Cursor::new(&bytes);
                match decode_server_raw(&mut cur) {
                    Ok(_) => cur.position() >= 6,
                    Err(HandshakeError::Truncated | HandshakeError::UnknownCode { .. }
                        | HandshakeError::BadLength { .. }) => cur.position() == 0,
                }
            }
        }
    }

    #[test]
    fn malformed_frames_are_refused_as_the_client_refuses_them() {
        // Code above 2.
        let mut wire = vec![0x03, 0x16];
        wire.extend_from_slice(&[0; 20]);
        assert_eq!(
            decode_server_raw(&mut Cursor::new(&wire)),
            Err(HandshakeError::UnknownCode { code: 3 })
        );
        // A key-shaped frame whose length is not exactly 0x16.
        for bad in [0x15u8, 0x17, 0x40] {
            let mut wire = vec![0x01, bad];
            wire.extend_from_slice(&[0; 80]);
            assert_eq!(
                decode_server_raw(&mut Cursor::new(&wire)),
                Err(HandshakeError::BadLength {
                    code: 1,
                    declared: bad
                })
            );
        }
        // On the header alone: the rest of a wrong frame is not waited for.
        assert_eq!(
            decode_server_raw(&mut Cursor::new(&[0x01, 0x18])),
            Err(HandshakeError::BadLength {
                code: 1,
                declared: 0x18
            })
        );
        // A length below the header itself.
        assert_eq!(
            decode_server_raw(&mut Cursor::new(&[0x01, 0x01, 0, 0])),
            Err(HandshakeError::BadLength {
                code: 1,
                declared: 1
            })
        );
    }
}
