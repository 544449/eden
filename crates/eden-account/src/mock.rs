//! A loopback auth-server peer: bytes in, bytes out, no socket.
//!
//! **A test utility**, compiled under `cfg(test)` or the `mock-server`
//! feature, and **synthetic from end to end**: its DH group is a 512-bit
//! prime generated for Eden's tests and belongs to no client build, so a
//! client configured with [`MockAuthServer::client_key_blob`] cannot talk to
//! anything real. No test reaches the game's servers; this is what
//! a handshake test talks to instead — in particular `eden-client`'s
//! `Session`, the one auth engine, through the `mock-server` feature.
//!
//! # It checks retail's send order, not just bytes
//!
//! With [`MockScript::strict_order`] on (the default), each client **read** —
//! one `feed` call, which is one client write on a transport that preserves
//! write boundaries — must carry exactly the batch retail sends:
//!
//! ```text
//! C: {1, 2 [, 22]}               one write, right after the key frame
//! S: AtoC 1 RegisterResponse     (sample bytes)
//! C: {0 ping, 35 motdCrc, 56}    one write — AtoC 1 gates 56
//! ```
//!
//! Anything else in those two positions is [`MockError::OutOfOrder`], naming
//! the batch it expected. After the login the mock answers in any grouping.
//! Over TCP a write boundary can merge with a later write; tests that need
//! the boundary use a transport that preserves it, or turn `strict_order`
//! off and check [`MockAuthServer::received`] themselves.
//!
//! # Built from the protocol, not from Eden's encoder
//!
//! A peer that reused [`crate::msg::CtoA::encode`]'s inverse, or
//! [`crate::crypto`]'s keying, would agree with Eden by construction. So:
//!
//! - **Its RC4 key derivation is independent.** It computes `S = A^b mod N`
//!   (the server's half, which the client never runs), then whitens
//!   `E XOR S` with Headquarter's five-SHA-1-round `arc4_hash` form and keys
//!   its own textbook RC4 — none of it shares a line with
//!   `crypto::whiten_rc4_key` or `crypto::Rc4`. A loopback that decrypts
//!   is therefore two keyings agreeing, not one keying run twice.
//! - **Its `CtoA` parser is a descriptor table** written from the
//!   client, not from `msg::ctoa`. It also enforces the
//!   wire invariant retail's sender guarantees: every encrypted opcode word
//!   carries `0x8000`.
//! - **Its `AtoC` bytes are written from the client's field table** by hand, as
//!   `msg`'s own tests do, and its first reply is the one `AtoC 1` Eden has
//!   bytes for: `01 00 a1 2c e7 2f ff ff ff ff`.
//!
//! **What it does not prove:** anything about the game's server. Its reply
//! choreography follows retail's order where it is known (the select, the
//! delete) and is otherwise a choice, stated on [`MockScript`]'s fields.
//!
//! Source: the whitening is Headquarter `code/client/network.c` `arc4_hash`.

// Byte-level protocol code over fixed-width arrays and wrapping 32-bit words;
// the same carve-out `crypto` makes, for the same reasons.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing
)]

use core::fmt;

use crate::crypto::{
    CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams, SERVER_MASK_LEN, server_shared_secret,
};
use crate::msg::PROVENANCE_MASK;
use crate::msg::atoc::{NET_SUCCESS, opcode as atoc_op};
use crate::msg::ctoa::opcode as ctoa_op;

// --- the synthetic group ----------------------------------------------------
//
// The same synthetic 512-bit prime `crypto`'s tests use, with `B = 4^b mod N`.
// Duplicated rather than shared because `crypto`'s copy is `cfg(test)` only.

const MOCK_N: [u8; DH_VALUE_LEN] = [
    0x83, 0xe2, 0xee, 0xa0, 0xf1, 0x4f, 0xdf, 0xcd, 0x99, 0x1d, 0xd5, 0xb7, 0x56, 0xb9, 0xfe, 0xc4,
    0x07, 0xf6, 0x61, 0xdb, 0x0f, 0xb1, 0x6d, 0xf1, 0x4f, 0x30, 0xb3, 0xa0, 0x17, 0x84, 0xe5, 0x42,
    0x98, 0xfa, 0xbe, 0xd4, 0x62, 0x6d, 0x38, 0xc9, 0xa9, 0xe3, 0xfb, 0x55, 0xe3, 0xa1, 0x70, 0x97,
    0x1d, 0x01, 0x59, 0xaa, 0x2a, 0xc2, 0x8c, 0x86, 0xc5, 0x1d, 0x7d, 0x75, 0xe9, 0xaf, 0x7a, 0xa9,
];

const MOCK_B: [u8; DH_VALUE_LEN] = [
    0x1f, 0x3e, 0x72, 0xd0, 0x0c, 0x46, 0xc0, 0xbf, 0x22, 0xab, 0x57, 0xca, 0x42, 0xc1, 0x32, 0xef,
    0xed, 0xb0, 0xdf, 0xd6, 0xd5, 0x74, 0xe7, 0x7d, 0x95, 0xa0, 0x5e, 0x03, 0x12, 0x17, 0x14, 0xd1,
    0xc1, 0x5c, 0xfe, 0x04, 0xb3, 0xf2, 0x12, 0x34, 0x60, 0x7f, 0x7c, 0x84, 0xac, 0x19, 0x2b, 0xcb,
    0x72, 0x3e, 0xad, 0xa7, 0x13, 0x0d, 0xad, 0xce, 0x2e, 0xe4, 0x7c, 0x2f, 0x0a, 0xb0, 0xed, 0x75,
];

const MOCK_SERVER_PRIVATE: [u8; DH_VALUE_LEN] = [
    0xc4, 0xd4, 0xc5, 0x63, 0x8b, 0xa7, 0xdc, 0x43, 0xef, 0x89, 0xa3, 0x31, 0x51, 0x1d, 0xba, 0xb9,
    0xc4, 0xd3, 0x89, 0xb0, 0x0e, 0x9b, 0x07, 0x1d, 0xe1, 0x7f, 0x1c, 0x38, 0x7d, 0xf1, 0xb6, 0xf8,
    0x26, 0x6f, 0xa3, 0x87, 0xd9, 0xa4, 0x63, 0x13, 0xb1, 0x16, 0x43, 0xc7, 0xf6, 0x9a, 0x03, 0xc0,
    0xa7, 0x30, 0xdf, 0x07, 0xe7, 0x18, 0x0e, 0x5e, 0x74, 0x96, 0x93, 0xb3, 0x08, 0x4b, 0x47, 0xa5,
];

/// An `AtoC 1`: `RegisterResponse {u32 0x2fe72ca1, ETerritory -1}`.
pub const SAMPLE_REGISTER_RESPONSE: [u8; 10] =
    [0x01, 0x00, 0xa1, 0x2c, 0xe7, 0x2f, 0xff, 0xff, 0xff, 0xff];

/// The auth connect header magic, re-stated rather than
/// imported, so the mock checks the client independently.
const PEER_AUTH_MAGIC: u32 = 0x000C_0400;

// The rest of the handshake framing, re-stated from the protocol for the same
// reason; `msg::handshake` holds the
// client's own copies and `tests::the_restated_framing_agrees_with_the_codec`
// pins the two together. Opcodes are NOT re-stated: they come from
// `msg::{ctoa,atoc}::opcode`, which the tests pin.

/// The connect header: `{magic, build, program id, trailer}`, four `u32`s.
const PEER_HEADER_LEN: usize = 16;
/// Connect header word 2.
const PEER_PROGRAM_ID: u32 = 1;
/// Connect header word 3.
const PEER_HEADER_TRAILER: u32 = 4;
/// A raw frame's `{u8 code, u8 length}` prefix.
const PEER_RAW_HEADER_LEN: usize = 2;
/// The client-public raw frame's code.
const PEER_RAW_CLIENT_PUBLIC: u8 = 0x00;
/// The client-public frame: the prefix and the 64-byte `A`.
const PEER_CLIENT_PUBLIC_FRAME_LEN: usize = PEER_RAW_HEADER_LEN + DH_VALUE_LEN;
/// The server key frame's length byte: the prefix and the 20-byte mask.
const PEER_RAW_SERVER_KEY_LEN: u8 = 0x16;
/// The server key frame's code, Headquarter's `MSG_SERVER_SEED`.
const PEER_MSG_SERVER_SEED: u8 = 1;
/// The raw error frame: code 2, length 6 (the prefix and a `u32` reason).
const PEER_RAW_ERROR_CODE: u8 = 2;
/// See [`PEER_RAW_ERROR_CODE`].
const PEER_RAW_ERROR_LEN: u8 = 6;
/// The client key blob, `{u32 version, u32 g, N[64], B[64]}`: word 0.
const PEER_KEY_BLOB_VERSION: u32 = 1;
/// The synthetic group's generator, key blob word 1.
const MOCK_GENERATOR: u32 = 4;
/// Key blob offsets.
const KEY_BLOB_G: usize = 4;
/// See [`KEY_BLOB_G`].
const KEY_BLOB_N: usize = 8;
/// See [`KEY_BLOB_G`].
const KEY_BLOB_B: usize = KEY_BLOB_N + DH_VALUE_LEN;

// The client's field bounds, for the mock's own `CtoA` table.

/// A `Guid` blob.
const PEER_GUID_LEN: usize = 16;
/// A character-name `wstr[20]`.
const PEER_NAME_BOUND: usize = 20;
/// `CtoA 1`'s strings and `CtoA 56`'s client kind, `wstr[32]`.
const PEER_WSTR32_BOUND: usize = 32;
/// `CtoA 9`'s summary, `arr(64)`.
const PEER_SUMMARY_RESERVE: usize = 64;
/// `NetAddress.family`, `AF_INET`.
const PEER_AF_INET: u16 = 2;
/// `NetAddress`'s zero tail after the IPv4 quad.
const PEER_NET_ADDRESS_PAD: usize = 16;

// The synthetic replies' values.

/// `AtoC 20`'s e-mail status.
const MOCK_EMAIL_STATUS: u32 = 1;
/// `AtoC 17`'s net billing info.
const MOCK_BILLING: u32 = 8;
/// `AtoC 17`'s unnamed `u8` slot.
const MOCK_UNNAMED_110: u8 = 27;
/// `AtoC 17`'s ownership words on the login instance.
const MOCK_OWNERSHIP_BITS: u64 = 0xff;
/// `ETerritory`.
const MOCK_TERRITORY: u32 = 2;
/// A summary's version word.
const PEER_SUMMARY_VERSION: u16 = 8;
/// The summary length.
const PEER_SUMMARY_LEN: usize = 62;
/// The two synthetic characters' `lastOutpost` map ids.
const MOCK_OUTPOSTS: [u16; 2] = [449, 4];
/// `AtoC 9`: the redirect's port (a TEST-NET-3 address, never dialled).
const MOCK_REDIRECT_PORT: u16 = 6112;

// --- the script -------------------------------------------------------------

/// One character the mock lists.
#[derive(Clone, Debug)]
pub struct MockCharacter {
    /// The name, `wstr[20]` — synthetic only.
    pub name: String,
    /// The character `Guid`.
    pub guid: [u8; PEER_GUID_LEN],
    /// The summary blob, at most 64 bytes.
    pub summary: Vec<u8>,
}

/// What the mock answers with. Every field is synthetic.
#[derive(Clone, Debug)]
pub struct MockScript {
    /// `byte[0]` of the key frame. `1`, Headquarter's `MSG_SERVER_SEED` id.
    pub key_frame_code: u8,
    /// `E`, fixed so a test is deterministic.
    pub mask: [u8; SERVER_MASK_LEN],
    /// Answer the client public with a raw error frame carrying this reason
    /// instead of a key.
    pub refuse_handshake: Option<u32>,
    /// The `AtoC 1` sent once `CtoA 2` arrives (plaintext). `AtoC 1` is the
    /// server's first encrypted message.
    pub register_response: Vec<u8>,
    /// `AtoC 7` records for `CtoA 56`.
    pub characters: Vec<MockCharacter>,
    /// `AtoC 3`'s network error code for `CtoA 56`.
    pub login_error: u32,
    /// `AtoC 17`'s `ETerritory`.
    pub territory: u32,
    /// `AtoC 9`: `mapToken`, IPv4, port, `playerToken`. The address is a
    /// TEST-NET-3 documentation address.
    pub redirect: (u32, [u8; 4], u16, u32),
    /// Enforce retail's first two encrypted batches read by read — see the
    /// module docs.
    pub strict_order: bool,
}

impl Default for MockScript {
    fn default() -> Self {
        Self {
            key_frame_code: PEER_MSG_SERVER_SEED,
            mask: [
                0x3c, 0x91, 0x07, 0xe2, 0x5d, 0xaa, 0x10, 0x6f, 0xc8, 0x23, 0x7e, 0x44, 0xb9, 0x01,
                0xde, 0x55, 0x9a, 0x6b, 0x32, 0xf0,
            ],
            refuse_handshake: None,
            register_response: SAMPLE_REGISTER_RESPONSE.to_vec(),
            characters: vec![
                MockCharacter {
                    name: "Synthetic Alpha".to_owned(),
                    guid: [0x44; PEER_GUID_LEN],
                    summary: synthetic_summary(MOCK_OUTPOSTS[0]),
                },
                MockCharacter {
                    name: "Synthetic Beta".to_owned(),
                    guid: [0x45; PEER_GUID_LEN],
                    summary: synthetic_summary(MOCK_OUTPOSTS[1]),
                },
            ],
            login_error: NET_SUCCESS,
            territory: MOCK_TERRITORY,
            // Synthetic tokens; the address is TEST-NET-3.
            redirect: (
                0x1234_5678,
                [203, 0, 113, 7],
                MOCK_REDIRECT_PORT,
                0xdead_beef,
            ),
            strict_order: true,
        }
    }
}

/// A 62-byte version-8 summary — `{u16 version = 8, u16 lastOutpost, ...}`. The
/// rest is zero, **not** the client's uninitialised padding.
#[must_use]
pub fn synthetic_summary(last_outpost: u16) -> Vec<u8> {
    let mut summary = vec![0u8; PEER_SUMMARY_LEN];
    summary[..2].copy_from_slice(&PEER_SUMMARY_VERSION.to_le_bytes());
    summary[2..4].copy_from_slice(&last_outpost.to_le_bytes());
    summary
}

// --- what the mock saw ------------------------------------------------------

/// One decoded field of a received `CtoA`.
#[derive(Clone, PartialEq, Eq)]
pub enum MockField {
    /// A 4-byte integer.
    Int(u32),
    /// A fixed blob.
    Blob(Vec<u8>),
    /// A `wstr`.
    Text(String),
    /// An `arr`.
    Array(Vec<u8>),
}

impl fmt::Debug for MockField {
    /// Integers print; everything else prints its length, as everywhere
    /// in this crate.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "Int({v})"),
            Self::Blob(b) => write!(f, "Blob({} bytes)", b.len()),
            Self::Text(s) => write!(f, "Text({} units)", s.encode_utf16().count()),
            Self::Array(a) => write!(f, "Array({} bytes)", a.len()),
        }
    }
}

/// One `CtoA` the mock received, decoded by its own descriptor table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReceivedCtoA {
    /// The opcode, low 15 bits.
    pub opcode: u16,
    /// The fields after the opcode word.
    pub fields: Vec<MockField>,
    /// Which feed call it completed in — messages sharing a number arrived
    /// in one read.
    pub read: usize,
}

impl ReceivedCtoA {
    /// Field `index` as an integer.
    #[must_use]
    pub fn int(&self, index: usize) -> Option<u32> {
        match self.fields.get(index) {
            Some(MockField::Int(v)) => Some(*v),
            _ => None,
        }
    }

    /// Field `index` as text.
    #[must_use]
    pub fn text(&self, index: usize) -> Option<&str> {
        match self.fields.get(index) {
            Some(MockField::Text(s)) => Some(s),
            _ => None,
        }
    }
}

/// Why the mock hung up. Each is a way the client broke the wire.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MockError {
    /// The 16-byte header is not `{0x000C0400, build, 1, 4}`.
    #[error("the connect header is not the documented one")]
    BadHeader,
    /// The client-public frame is not `{0x00, 66, A[64]}`.
    #[error("the client public frame is malformed")]
    BadClientFrame,
    /// `A` is 0 or not below `N`.
    #[error("the client public is out of range")]
    BadPublic,
    /// An encrypted opcode word without `0x8000`.
    #[error("CtoA {opcode} arrived without the 0x8000 provenance bit")]
    MissingProvenance {
        /// The opcode.
        opcode: u16,
    },
    /// An opcode the mock's table does not know.
    #[error("CtoA {opcode} is not in the mock's descriptor table")]
    UnknownOpcode {
        /// The opcode.
        opcode: u16,
    },
    /// A field over its descriptor's bound, or bad UTF-16.
    #[error("CtoA {opcode} has a field over its bound")]
    Malformed {
        /// The opcode.
        opcode: u16,
    },
    /// Bytes after the mock closed.
    #[error("bytes arrived after the mock closed")]
    Closed,
    /// A read that should have been one of retail's two fixed batches was
    /// not (only with `strict_order`).
    #[error("expected the batch {expected} in one write, got {got:?} (first {len} of the read)")]
    OutOfOrder {
        /// The batch retail sends here.
        expected: &'static str,
        /// The first opcodes of the read, zero-padded.
        got: [u16; 4],
        /// How many opcodes the read carried (capped at 4 in `got`).
        len: usize,
    },
}

/// Where the send-order check is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OrderStage {
    /// The first encrypted read: `{1, 2 [, 22]}`.
    Preamble,
    /// The read after `AtoC 1`: `{0, 35, 56}`.
    LoginBatch,
    /// Past the login; any grouping.
    Free,
}

const PREAMBLE: &str = "{1, 2 [, 22]}";
const LOGIN_BATCH: &str = "{0 ping, 35 motdCrc, 56 login}";

// --- the peer ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Header,
    ClientPublic,
    Encrypted,
    Closed,
}

/// The mock server. Feed it the client's bytes; take its replies.
pub struct MockAuthServer {
    script: MockScript,
    params: DhParams,
    phase: Phase,
    inbound: Vec<u8>,
    recv: Option<MockRc4>,
    send: Option<MockRc4>,
    outbound: Vec<u8>,
    received: Vec<ReceivedCtoA>,
    header: Option<[u32; 4]>,
    reads: usize,
    order: OrderStage,
}

impl fmt::Debug for MockAuthServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockAuthServer")
            .field("phase", &self.phase)
            .field("received", &self.received.len())
            .finish_non_exhaustive()
    }
}

impl MockAuthServer {
    /// A mock waiting for the connect header.
    ///
    /// # Panics
    ///
    /// Never: the synthetic group is checked by `crypto`'s own tests.
    #[must_use]
    pub fn new(script: MockScript) -> Self {
        #[allow(
            clippy::expect_used,
            reason = "a compile-time synthetic group; crypto's tests pin it"
        )]
        let params =
            DhParams::new(&MOCK_N, MOCK_GENERATOR, &MOCK_B).expect("the synthetic group is valid");
        Self {
            script,
            params,
            phase: Phase::Header,
            inbound: Vec::new(),
            recv: None,
            send: None,
            outbound: Vec::new(),
            received: Vec::new(),
            header: None,
            reads: 0,
            order: OrderStage::Preamble,
        }
    }

    /// The 136-byte blob a client must be configured with to talk to this
    /// mock: `{1, 4, N, B}` of the synthetic group.
    #[must_use]
    pub fn client_key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
        let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
        blob[..KEY_BLOB_G].copy_from_slice(&PEER_KEY_BLOB_VERSION.to_le_bytes());
        blob[KEY_BLOB_G..KEY_BLOB_N].copy_from_slice(&MOCK_GENERATOR.to_le_bytes());
        blob[KEY_BLOB_N..KEY_BLOB_B].copy_from_slice(&MOCK_N);
        blob[KEY_BLOB_B..].copy_from_slice(&MOCK_B);
        blob
    }

    /// The connect header's four words, once received.
    #[must_use]
    pub const fn header(&self) -> Option<[u32; 4]> {
        self.header
    }

    /// Every `CtoA` received, in order.
    #[must_use]
    pub fn received(&self) -> &[ReceivedCtoA] {
        &self.received
    }

    /// Whether the key frame has gone out.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.phase == Phase::Encrypted
    }

    /// Takes everything queued for the client.
    pub fn take_outbound(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.outbound)
    }

    /// Queues an `AtoC` the script does not produce — plaintext, enciphered
    /// here in order. For fault tests: a malformed message, an unsolicited
    /// feed. Ignored before the key frame.
    pub fn inject_plain(&mut self, plain: &[u8]) {
        self.push_plain(plain);
    }

    /// Queues bytes exactly as given, never enciphered.
    pub fn inject_raw(&mut self, raw: &[u8]) {
        self.outbound.extend_from_slice(raw);
    }

    /// One read's worth of client bytes.
    ///
    /// # Errors
    ///
    /// [`MockError`] when the client broke the wire; the mock is closed.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), MockError> {
        self.reads += 1;
        match self.phase {
            Phase::Closed => return Err(MockError::Closed),
            Phase::Encrypted => {
                let mut fresh = bytes.to_vec();
                if let Some(rc4) = self.recv.as_mut() {
                    rc4.apply(&mut fresh);
                }
                self.inbound.extend_from_slice(&fresh);
            }
            Phase::Header | Phase::ClientPublic => self.inbound.extend_from_slice(bytes),
        }
        let result = self.advance();
        if result.is_err() {
            self.phase = Phase::Closed;
        }
        result
    }

    fn advance(&mut self) -> Result<(), MockError> {
        loop {
            match self.phase {
                Phase::Header => {
                    if self.inbound.len() < PEER_HEADER_LEN {
                        return Ok(());
                    }
                    let words: Vec<u32> = self.inbound[..PEER_HEADER_LEN]
                        .as_chunks::<{ size_of::<u32>() }>()
                        .0
                        .iter()
                        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect();
                    if words[0] != PEER_AUTH_MAGIC
                        || words[2] != PEER_PROGRAM_ID
                        || words[3] != PEER_HEADER_TRAILER
                    {
                        return Err(MockError::BadHeader);
                    }
                    self.header = Some([words[0], words[1], words[2], words[3]]);
                    self.inbound.drain(..PEER_HEADER_LEN);
                    self.phase = Phase::ClientPublic;
                }
                Phase::ClientPublic => {
                    if self.inbound.len() < PEER_RAW_HEADER_LEN {
                        return Ok(());
                    }
                    if self.inbound[0] != PEER_RAW_CLIENT_PUBLIC
                        || usize::from(self.inbound[1]) != PEER_CLIENT_PUBLIC_FRAME_LEN
                    {
                        return Err(MockError::BadClientFrame);
                    }
                    if self.inbound.len() < PEER_CLIENT_PUBLIC_FRAME_LEN {
                        return Ok(());
                    }
                    let mut public = [0u8; DH_VALUE_LEN];
                    public.copy_from_slice(
                        &self.inbound[PEER_RAW_HEADER_LEN..PEER_CLIENT_PUBLIC_FRAME_LEN],
                    );
                    self.inbound.drain(..PEER_CLIENT_PUBLIC_FRAME_LEN);
                    self.accept_public(&public)?;
                    if self.phase == Phase::Closed {
                        return Ok(());
                    }
                    // Anything behind the frame was enciphered by a client
                    // that keyed early; it cannot have, but decrypt it in
                    // order rather than assume.
                    if let Some(rc4) = self.recv.as_mut() {
                        rc4.apply(&mut self.inbound);
                    }
                }
                Phase::Encrypted => return self.drain_ctoa(),
                Phase::Closed => return Ok(()),
            }
        }
    }

    fn accept_public(&mut self, public: &[u8; DH_VALUE_LEN]) -> Result<(), MockError> {
        if let Some(reason) = self.script.refuse_handshake {
            self.outbound
                .extend_from_slice(&[PEER_RAW_ERROR_CODE, PEER_RAW_ERROR_LEN]);
            self.outbound.extend_from_slice(&reason.to_le_bytes());
            self.phase = Phase::Closed;
            return Ok(());
        }
        let secret = server_shared_secret(&self.params, &MOCK_SERVER_PRIVATE, public)
            .ok_or(MockError::BadPublic)?;
        let mut mixed = [0u8; SERVER_MASK_LEN];
        for (out, (e, s)) in mixed
            .iter_mut()
            .zip(self.script.mask.iter().zip(secret.iter()))
        {
            *out = e ^ s;
        }
        let key = whiten_sha1_rounds(&mixed);
        self.recv = Some(MockRc4::new(&key));
        self.send = Some(MockRc4::new(&key));
        self.outbound
            .extend_from_slice(&[self.script.key_frame_code, PEER_RAW_SERVER_KEY_LEN]);
        self.outbound.extend_from_slice(&self.script.mask);
        self.phase = Phase::Encrypted;
        Ok(())
    }

    fn drain_ctoa(&mut self) -> Result<(), MockError> {
        let mut batch = Vec::new();
        while let Some((msg, len)) = parse_ctoa(&self.inbound, self.reads)? {
            self.inbound.drain(..len);
            batch.push(msg);
        }
        if self.script.strict_order {
            self.check_order(&batch)?;
        }
        for msg in batch {
            self.respond(&msg);
            self.received.push(msg);
        }
        Ok(())
    }

    /// Retail's batches, read by read. A read that ends mid-message
    /// is a write split in two, which retail's one `send()` never is.
    fn check_order(&mut self, batch: &[ReceivedCtoA]) -> Result<(), MockError> {
        let ops: Vec<u16> = batch.iter().map(|m| m.opcode).collect();
        let whole = self.inbound.is_empty();
        // Nothing encrypted in this read (the key frame's own read): no batch
        // yet, nothing to judge.
        if ops.is_empty() && whole {
            return Ok(());
        }
        let (expected, ok, next) = match self.order {
            OrderStage::Free => return Ok(()),
            OrderStage::Preamble => (
                PREAMBLE,
                whole
                    && (ops == [ctoa_op::UNNAMED_1, ctoa_op::UNNAMED_2]
                        || ops
                            == [
                                ctoa_op::UNNAMED_1,
                                ctoa_op::UNNAMED_2,
                                ctoa_op::SET_LANGUAGE,
                            ]),
                OrderStage::LoginBatch,
            ),
            OrderStage::LoginBatch => (
                LOGIN_BATCH,
                whole
                    && ops
                        == [
                            ctoa_op::PING,
                            ctoa_op::MOTD_CRC,
                            ctoa_op::ACCOUNT_LOGIN_PORTAL,
                        ],
                OrderStage::Free,
            ),
        };
        if !ok {
            let mut got = [0u16; 4];
            for (slot, op) in got.iter_mut().zip(ops.iter()) {
                *slot = *op;
            }
            return Err(MockError::OutOfOrder {
                expected,
                got,
                len: ops.len(),
            });
        }
        self.order = next;
        Ok(())
    }

    fn respond(&mut self, msg: &ReceivedCtoA) {
        let trans = msg.int(0).unwrap_or(0);
        match msg.opcode {
            // Heartbeat: echo the timestamp. Assumed: the server does the same.
            ctoa_op::PING => self.push_plain(&atoc_u32s(atoc_op::PING_RESPONSE, &[trans])),
            // After the preamble: the first reply. It gates the client's `{0,
            // 35, 56}`.
            ctoa_op::UNNAMED_2 => {
                let register = self.script.register_response.clone();
                self.push_plain(&register);
            }
            ctoa_op::ACCOUNT_LOGIN_PORTAL => {
                for character in self.script.characters.clone() {
                    self.push_plain(&atoc_character(trans, &character));
                }
                self.push_plain(&atoc_account_info(trans, self.script.territory, true));
                self.push_plain(&atoc_u32s(
                    atoc_op::ACCOUNT_EMAIL_STATUS,
                    &[trans, MOCK_EMAIL_STATUS],
                ));
                self.push_plain(&atoc_u32s(
                    atoc_op::ERROR_RESPONSE,
                    &[trans, self.script.login_error],
                ));
            }
            // The select: 20, a reduced 17, 3.
            ctoa_op::CHARACTER_SELECT => {
                self.push_plain(&atoc_u32s(
                    atoc_op::ACCOUNT_EMAIL_STATUS,
                    &[trans, MOCK_EMAIL_STATUS],
                ));
                self.push_plain(&atoc_account_info(trans, self.script.territory, false));
                self.push_plain(&atoc_u32s(atoc_op::ERROR_RESPONSE, &[trans, NET_SUCCESS]));
            }
            // The delete: one AtoC 3; a friend remove / move or rename: the
            // transaction's `AtoC 3`.
            ctoa_op::CHARACTER_DELETE | ctoa_op::FRIEND_UPDATE | ctoa_op::FRIEND_SET_NAME => {
                self.push_plain(&atoc_u32s(atoc_op::ERROR_RESPONSE, &[trans, NET_SUCCESS]));
            }
            ctoa_op::REQUEST_GAME_INSTANCE | ctoa_op::REQUEST_GUILD_HALL => {
                let map_id = msg.int(2).unwrap_or(0);
                let redirect = atoc_redirect(trans, map_id, self.script.redirect);
                self.push_plain(&redirect);
            }
            // `AtoC 38`, then the transaction's `AtoC 3`.
            ctoa_op::SHOP_GET_PROMOTION_BITS => {
                self.push_plain(&atoc_u32s(atoc_op::SHOP_PROMOTION_BITS, &[trans, 0]));
                self.push_plain(&atoc_u32s(atoc_op::ERROR_RESPONSE, &[trans, NET_SUCCESS]));
            }
            // A friend add: the friend name back as the canonical alias
            // (`AtoC 4`), then `AtoC 3`.
            // Assumed: the server's order.
            ctoa_op::FRIEND_ADD => {
                let mut string = atoc_u32s(atoc_op::STRING_RESPONSE, &[trans]);
                push_wstr(&mut string, msg.text(3).unwrap_or_default());
                self.push_plain(&string);
                self.push_plain(&atoc_u32s(atoc_op::ERROR_RESPONSE, &[trans, NET_SUCCESS]));
            }
            _ => {}
        }
    }

    fn push_plain(&mut self, plain: &[u8]) {
        let Some(rc4) = self.send.as_mut() else {
            return;
        };
        let mut bytes = plain.to_vec();
        rc4.apply(&mut bytes);
        self.outbound.extend_from_slice(&bytes);
    }
}

// --- CtoA, by the client's send table ---------------------------------------

#[derive(Clone, Copy)]
enum D {
    Int,
    Blob(usize),
    Wstr(usize),
    Arr(usize),
}

/// The client's descriptors, for the opcodes an Eden client sends.
fn descriptors(opcode: u16) -> Option<&'static [D]> {
    use ctoa_op as op;
    Some(match opcode {
        op::PING
        | op::DISCONNECT
        | op::SET_PLAYER_STATUS
        | op::SET_LANGUAGE
        | op::MOTD_CRC
        | op::SHOP_GET_PROMOTION_BITS => &[D::Int],
        op::UNNAMED_1 => &[D::Wstr(PEER_WSTR32_BOUND), D::Wstr(PEER_WSTR32_BOUND)],
        op::UNNAMED_2 => &[D::Int, D::Blob(PEER_GUID_LEN)],
        op::CHARACTER_DELETE | op::UNNAMED_8 | op::CHARACTER_SELECT => {
            &[D::Int, D::Wstr(PEER_NAME_BOUND)]
        }
        op::CHARACTER_SET_DATA => &[
            D::Int,
            D::Wstr(PEER_NAME_BOUND),
            D::Arr(PEER_SUMMARY_RESERVE),
        ],
        op::REQUEST_GUILD_HALL => &[
            D::Int,
            D::Int,
            D::Int,
            D::Int,
            D::Int,
            D::Blob(PEER_GUID_LEN),
        ],
        op::REQUEST_GAME_INSTANCE => &[D::Int, D::Int, D::Int, D::Int, D::Int, D::Int],
        op::FRIEND_UPDATE => &[D::Int, D::Int, D::Blob(PEER_GUID_LEN)],
        op::FRIEND_ADD => &[
            D::Int,
            D::Int,
            D::Wstr(PEER_NAME_BOUND),
            D::Wstr(PEER_NAME_BOUND),
        ],
        op::FRIEND_SET_NAME => &[D::Int, D::Blob(PEER_GUID_LEN), D::Wstr(PEER_NAME_BOUND)],
        op::ACCOUNT_LOGIN_PORTAL => &[
            D::Int,
            D::Blob(PEER_GUID_LEN),
            D::Blob(PEER_GUID_LEN),
            D::Wstr(PEER_NAME_BOUND),
            D::Wstr(PEER_WSTR32_BOUND),
        ],
        _ => return None,
    })
}

/// One `CtoA` from the front of `buf`, or `None` if it is incomplete.
fn parse_ctoa(buf: &[u8], read: usize) -> Result<Option<(ReceivedCtoA, usize)>, MockError> {
    let mut at = 0usize;
    let Some(word) = take(buf, &mut at, 2) else {
        return Ok(None);
    };
    let word = u16::from_le_bytes([word[0], word[1]]);
    let opcode = word & !PROVENANCE_MASK;
    if word & PROVENANCE_MASK == 0 {
        return Err(MockError::MissingProvenance { opcode });
    }
    let table = descriptors(opcode).ok_or(MockError::UnknownOpcode { opcode })?;
    let mut fields = Vec::with_capacity(table.len());
    for d in table {
        let field = match *d {
            D::Int => match take(buf, &mut at, 4) {
                Some(b) => MockField::Int(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                None => return Ok(None),
            },
            D::Blob(n) => match take(buf, &mut at, n) {
                Some(b) => MockField::Blob(b.to_vec()),
                None => return Ok(None),
            },
            D::Wstr(bound) => {
                let Some(n) = take(buf, &mut at, 2) else {
                    return Ok(None);
                };
                let units = usize::from(u16::from_le_bytes([n[0], n[1]]));
                if units >= bound {
                    return Err(MockError::Malformed { opcode });
                }
                let Some(b) = take(buf, &mut at, units * 2) else {
                    return Ok(None);
                };
                let wide: Vec<u16> = b
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                MockField::Text(
                    String::from_utf16(&wide).map_err(|_| MockError::Malformed { opcode })?,
                )
            }
            D::Arr(reserve) => {
                let Some(n) = take(buf, &mut at, 2) else {
                    return Ok(None);
                };
                let count = usize::from(u16::from_le_bytes([n[0], n[1]]));
                if count > reserve {
                    return Err(MockError::Malformed { opcode });
                }
                match take(buf, &mut at, count) {
                    Some(b) => MockField::Array(b.to_vec()),
                    None => return Ok(None),
                }
            }
        };
        fields.push(field);
    }
    Ok(Some((
        ReceivedCtoA {
            opcode,
            fields,
            read,
        },
        at,
    )))
}

fn take<'a>(buf: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
    let end = at.checked_add(n)?;
    let slice = buf.get(*at..end)?;
    *at = end;
    Some(slice)
}

// --- AtoC, by the client's field table --------------------------------------

/// `{u16 op, u32...}` — opcodes 0, 3, 20, 38, whose fields are all `u32`.
#[must_use]
pub fn atoc_u32s(opcode: u16, words: &[u32]) -> Vec<u8> {
    let mut out = opcode.to_le_bytes().to_vec();
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

fn push_wstr(out: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&(units.len() as u16).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
}

fn push_arr(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// `AtoC 7`: `{trans, Guid, network error code, wstr[20], arr(64)}`.
fn atoc_character(trans: u32, character: &MockCharacter) -> Vec<u8> {
    let mut out = atoc_u32s(atoc_op::CHARACTER_LIST_DATA, &[trans]);
    out.extend_from_slice(&character.guid);
    out.extend_from_slice(&NET_SUCCESS.to_le_bytes());
    push_wstr(&mut out, &character.name);
    push_arr(&mut out, &character.summary);
    out
}

/// `AtoC 17`: `{trans, ETerritory, u32, u64, u64, Guid, Guid, billing,
/// arr(200), u8, u32}`. `full = false` is the select's reduced instance:
/// zero ownership words and an empty feature array.
fn atoc_account_info(trans: u32, territory: u32, full: bool) -> Vec<u8> {
    let mut out = atoc_u32s(atoc_op::ACCOUNT_INFO, &[trans, territory, 0]);
    let owned: u64 = if full { MOCK_OWNERSHIP_BITS } else { 0 };
    out.extend_from_slice(&owned.to_le_bytes());
    out.extend_from_slice(&owned.to_le_bytes());
    out.extend_from_slice(&[0x11; PEER_GUID_LEN]);
    out.extend_from_slice(&[0x44; PEER_GUID_LEN]);
    out.extend_from_slice(&MOCK_BILLING.to_le_bytes());
    if full {
        push_arr(&mut out, &[1, 0, 0, 0, 2, 0, 0, 0]);
    } else {
        push_arr(&mut out, &[]);
    }
    out.push(MOCK_UNNAMED_110);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// `AtoC 9`: `{trans, mapToken, mapId, NetAddress[24], playerToken}`, the
/// address `{AF_INET, port big-endian, quad, zero[16]}`.
fn atoc_redirect(
    trans: u32,
    map_id: u32,
    (token, quad, port, player): (u32, [u8; 4], u16, u32),
) -> Vec<u8> {
    let mut out = atoc_u32s(atoc_op::REDIRECT_CLIENT_RESPONSE, &[trans, token, map_id]);
    out.extend_from_slice(&PEER_AF_INET.to_le_bytes());
    out.extend_from_slice(&port.to_be_bytes());
    out.extend_from_slice(&quad);
    out.extend_from_slice(&[0u8; PEER_NET_ADDRESS_PAD]);
    out.extend_from_slice(&player.to_le_bytes());
    out
}

// --- the independent keying -------------------------------------------------

/// Headquarter's `arc4_hash`: SHA-1's round functions and constants over
/// SHA-1's initial state, added back into the key words — in **its own**
/// register schedule, which is not the textbook `R(a,b,c,d,e)` rotation.
/// Written as HQ writes it. The same function `crypto::whiten_rc4_key`
/// computes in the client's unrolled form; `crypto`'s tests pin the two against
/// each other.
#[allow(clippy::many_single_char_names)]
pub(crate) fn whiten_sha1_rounds(key: &[u8; SERVER_MASK_LEN]) -> [u8; SERVER_MASK_LEN] {
    const K0: u32 = 0x5A82_7999;
    const K1: u32 = 0x6ED9_EBA1;
    let mut w = [0u32; 5];
    for (word, chunk) in w.iter_mut().zip(key.as_chunks::<4>().0.iter()) {
        *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    let (mut a, mut b, mut c, mut d, mut e) = (
        0x6745_2301_u32,
        0xEFCD_AB89_u32,
        0x98BA_DCFE_u32,
        0x1032_5476_u32,
        0xC3D2_E1F0_u32,
    );
    let ch = |x: u32, y: u32, z: u32| z ^ (x & (y ^ z));

    e = e
        .wrapping_add(a.rotate_left(5))
        .wrapping_add(ch(b, c, d))
        .wrapping_add(K0)
        .wrapping_add(w[0]);
    b = b.rotate_left(30);
    d = d
        .wrapping_add(e.rotate_left(5))
        .wrapping_add(ch(a, b, c))
        .wrapping_add(K0)
        .wrapping_add(w[1]);
    a = a.rotate_left(30);
    c = c
        .wrapping_add(d.rotate_left(5))
        .wrapping_add(ch(e, a, b))
        .wrapping_add(K0)
        .wrapping_add(w[2]);
    e = e.rotate_left(30);
    e = e
        .wrapping_add(a.rotate_left(5))
        .wrapping_add(b ^ c ^ d)
        .wrapping_add(K1)
        .wrapping_add(w[3]);
    b = b.rotate_left(30);
    d = d
        .wrapping_add(e.rotate_left(5))
        .wrapping_add(a ^ b ^ c)
        .wrapping_add(K1)
        .wrapping_add(w[4]);
    a = a.rotate_left(30);

    let out = [
        w[0].wrapping_add(a),
        w[1].wrapping_add(b),
        w[2].wrapping_add(c),
        w[3].wrapping_add(d),
        w[4].wrapping_add(e),
    ];
    let mut bytes = [0u8; SERVER_MASK_LEN];
    for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(out.iter()) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// Textbook RC4, written apart from `crypto::Rc4`.
struct MockRc4 {
    s: Vec<usize>,
    i: usize,
    j: usize,
}

impl MockRc4 {
    fn new(key: &[u8]) -> Self {
        let mut s: Vec<usize> = (0..256).collect();
        let mut j = 0usize;
        for i in 0..256 {
            j = (j + s[i] + usize::from(key[i % key.len()])) % 256;
            s.swap(i, j);
        }
        Self { s, i: 0, j: 0 }
    }

    fn apply(&mut self, buf: &mut [u8]) {
        for byte in buf {
            self.i = (self.i + 1) % 256;
            self.j = (self.j + self.s[self.i]) % 256;
            self.s.swap(self.i, self.j);
            *byte ^= self.s[(self.s[self.i] + self.s[self.j]) % 256] as u8;
        }
    }
}

#[cfg(test)]
mod tests;
