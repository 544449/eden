//! The game connection as a state machine: what the codec deliberately does
//! not sequence.
//!
//! [`super`] is *"pure functions over byte buffers: no socket, no clock, no
//! key"*, and says so in terms: **"Nothing here knows that `EnterWorld`
//! follows `LoadMap`."** This module is the thing that knows. It owns where
//! the connection is, what arrives next, what Eden sends in answer, and what a
//! caller may ask it for.
//!
//! It is the transport-C sibling of [`crate::file::session::FileSession`] and
//! is deliberately the same shape: events in, [`Action`]s out, **no socket, no
//! clock and no key**.
//!
//! # The load sequence
//!
//! ```text
//!   server                                   client (Eden)
//!   ------                                   -------------
//!   380 ChapterMask  ─┐
//!   390 ConfigEnd     │ the opening set, sent unprompted
//!   381 Character     │ on the transferred connection
//!   409 MapData      ─┘
//!                                    ◀── CtoS 145 RequestLanguage
//!   <the item stream>
//!   153 MissionUnlock
//!   427 StartLocation
//!   408/406*/407 the asset manifest
//!                                    ◀── CtoS 136 AckAggregate
//!   405 LoadMap        ◀── the map id and the spawn point
//!                                    ◀── CtoS 144 ReadyToPlay
//!   242 TeamToken
//!   <31 Connect, 32 Create*, party>
//!   398 EnterWorld     ◀── the simulation may start
//! ```
//!
//! | Step | Order | OpenTyria (a server a real client loads a map against) |
//! |---|---|---|
//! | opening set | `380, 390, 381, 409` then `CtoS 145` | `GameSrv_SendInitialPackets`: 380, 390, 381, 409 |
//! | items reply | item stream, `153`, `427`, first `406` | `HandleInstanceLoadRequestItems`: …, `SendCurrentMap`(153), `SendReadyForMapSpawn`(427), `SendDownloadManifest`(408/406/407) |
//! | spawn | `CtoS 136` → `405` | `HandleInstanceLoadRequestSpawn` → `GAME_SMSG_INSTANCE_LOAD_SPAWN_POINT` (405) |
//! | players | `CtoS 144` → `242`, agents, `398` | `HandleInstanceLoadRequestPlayers`: …, `SendInstanceLoaded`(242), …, `SendInstanceLoadFinish`(398) |
//!
//! OpenTyria's opcode names are Headquarter's, errors included; this module uses
//! [`super::table`]'s. The send order is what makes a real client load a map against OpenTyria.
//!
//! # The character-creation instance
//!
//! `CtoA 41` with map type 11 hands the client a game server that opens with
//! `380` and then `393` instead of `390, 381, 409`:
//!
//! ```text
//!   380 ChapterMask
//!   393 CreationDataBegin          ──▶ CtoS 137 ack      (CreationData)
//!   390 ConfigEnd, <unlock stream>
//!   394 CreationDataEnd            ──▶ CtoS 138 ack      (CreationReady)
//!                                  ──▶ CtoS 96 + 7 × 132 preview, caller-driven
//!                                  ──▶ CtoS 139 create   (CreationSubmitted)
//!   395 CreationError              ◀── back to CreationReady; 139 may be re-sent
//!   392 CreationComplete           ◀── CharacterCreated; the caller sends CtoA 10
//! ```
//!
//! - **`393` → `137`**: the client sends the ack once connected, and only on a
//!   creation instance — else it sends the language request. Here the
//!   connection is keyed before any `StoC` decodes, so the ack goes out on
//!   `393`.
//! - **`394` → `138`**: the client sends the ack, then opens the create screen.
//! - **Preview and create are the caller's.** The screen sends them
//!   (the profession change, the create attempt),
//!   so they are methods here, not reactions: [`GameSession::preview_profession`]
//!   and [`GameSession::create_character`]. Both are refused outside
//!   [`Phase::CreationReady`], which is the client's own gate:
//!   the create attempt disables the screen's controls and only `395`
//!   re-enables it.
//! - **`392`**: the client selects the new character by name — `CtoA 10` on
//!   the **account** link, which this crate does not hold.
//!   [`GameSession::created_character`] is what that caller reads.
//! - **`395`**: the create screen re-enables and shows the error; the machine
//!   returns to [`Phase::CreationReady`] and keeps the code in
//!   [`GameSession::creation_rejection`].
//!
//! **The unlock stream between `393` and `394` and `153 MissionUnlock`
//! (between `139` and `392`) decode**, through Headquarter-grade descriptor
//! lists ([`super::table::FieldSource`]). The sequencing is tested over
//! synthetic transcripts.
//!
//! # What Eden sends
//!
//! [`mod@super::encode`] takes its descriptor list from the caller:
//!
//! | `CtoS` | Fields | Notes |
//! |---|---|---|
//! | 136 `AckAggregate` | **none** — two wire bytes, the opcode word alone | OpenTyria's `GAME_CMSG_0136` is `{HEADER}` |
//! | 145 `RequestLanguage` | `{u8, u8}` | The text and the audio language, each `0` when the client does not have it; OpenTyria's `GAME_CMSG_0145` is `{HEADER, BYTE, BYTE}`. Here [`GameSessionConfig::language`] and `AUDIO_LANGUAGE` |
//! | 148 `SetLanguage` | `{u8}` | The text language, on a change while the connection is up ([`GameSession::set_language`]) |
//! | 144 `ReadyToPlay` | `{blob(16), u8}` | `0x1005, 0x104`; 4 + 16 + 4 = **24** unpacked. **Values**: the blob is the persistent system GUID (`CtoA 2`'s) and the field `1` — the GUID is the player's and defaults to zeros |
//! | 9 `PingReply` | `{u32 rate, u32 gamepad}` | Sent for every `StoC 12` ([`super::ctos`]) |
//! | 10, 11 hardware / platform report | the client's send formats | Sent right after keying **only** when [`GameSessionConfig`] carries them |
//!
//! OpenTyria ignores the payload of the load requests:
//! `HandleInstanceLoadRequestPlayers` and `HandleInstanceLoadRequestItems` both open
//! with `UNREFERENCED_PARAMETER(msg)`. **`CtoS 136` carries no fields at all.**
//!
//! # The provenance bit is set on every send
//!
//! [`super::encode::PROVENANCE_MASK`] `| opcode`, on all four. OpenTyria's
//! receive loop reads `le16dec(input) & ~GAME_CMSG_MASK` with `GAME_CMSG_MASK
//! 0x8000`, i.e. it strips the bit from **every** inbound client message
//! unconditionally. It is a [`GameSessionConfig`] field rather than a constant
//! for the reason [`mod@super::encode`] gives.
//!
//! # The cipher is not here, and the seam is not negotiable
//!
//! [`super::stream`]: RC4 is a stateful stream cipher, so the resumption point
//! of a partial read *is* the keystream position, and framing sits inside it.
//! This module is fed **already-decrypted plaintext** and holds no key — the
//! same seam [`StreamDecoder`] draws, for the same reason. `eden-network` may
//! name only `eden-core` and `eden-compress`, so it could not hold one anyway.
//!
//! The consequence is visible in the alphabet and is the one thing a driver
//! must get right: [`Action::SendClear`] carries bytes that must reach the
//! socket **unencrypted**, [`Action::Send`] carries bytes the driver must
//! encrypt, and [`Action::ServerKey`] hands back both the masked key material
//! and the ciphertext that arrived behind it. They are three variants rather
//! than one because encrypting the Diffie-Hellman frame is unrecoverable and
//! silent.
//!
//! # Untrusted input
//!
//! Every byte below is the server's. The four untrusted-input questions, for the
//! **sequencing** layer specifically — the field-level answers are
//! [`super::stream`]'s and are not restated:
//!
//! 1. **Minimum valid input.** One byte. Fewer than two never completes the
//!    handshake frame's header; fewer than two after it never completes an
//!    opcode. Nothing is parsed before it is whole.
//! 2. **Maximum allocation, in bytes, for a hostile server.** Two buffers,
//!    both bounded by their structure:
//!
//!    | Buffer | Bound |
//!    |---|---|
//!    | cleartext handshake | ≤ 21 bytes + one socket read — see "Why the handshake needs no bound" |
//!    | plaintext reassembly | [`super::stream::MAX_MESSAGE_WIRE_BYTES`] (1,086) + one socket read — [`StreamDecoder`]'s own argument |
//!
//!    No message payload is kept but the fixed-size `405` and `392`, and no
//!    allocation here is sized from a wire count.
//! 3. **Truncation.** A split anywhere is reassembly, never an error — inside
//!    the two-byte handshake header, inside its payload, inside an opcode
//!    word, inside a field. The sender flushes at 1460 bytes regardless of
//!    where a message ends, so a split mid-field
//!    is the ordinary case and not the edge one.
//! 4. **Unknown opcode.** [`super::error::GameDecodeError`], and **fatal**:
//!    with no length prefix an undecodable message cannot be skipped, so the
//!    stream is desynchronised permanently. That is the client's own outcome
//!    (the connection is torn down) and this module reproduces it —
//!    [`GameSession::handle`] returns the error and moves to
//!    [`Phase::Stopped`]. Every registered opcode decodes (most of them at
//!    Headquarter's grade), so what remains fatal is what is fatal to the
//!    client: an unregistered opcode, an over-long count.
//! 5. **Out-of-order message.** **Counted, never an error**, and that is a
//!    protocol property rather than leniency. The account link's equivalent is
//!    recorded in `eden-client`'s `session.rs` — *"the link is a subscription
//!    feed, so an unwanted opcode is normal traffic"* — and the game link is
//!    the same shape only more so: this module acts on **twelve** opcodes.
//!    Phase advances on the marker opcodes and on nothing else;
//!    [`GameSession::unhandled`] is the counter that replaces a log line per
//!    occurrence. A *repeated* marker is likewise counted, not fatal: a second
//!    instance transition replays the whole `380 … 398` sequence on the same
//!    connection.
//!
//! # Why the handshake needs no bound
//!
//! The cleartext accumulator is the obvious place for a peer to grow a buffer
//! by never completing a frame, and it cannot, for the same structural reason
//! [`super::stream`] gives for its own: **a truncation implies fewer bytes
//! than the one legal frame consumes.**
//!
//! [`decode_raw_frame`] reads two header bytes and then requires
//! `byte[1] == 0x16` **exactly** — the client accepts one inbound raw frame
//! shape and no other. So there are three cases and
//! only one of them retains anything:
//!
//! | buffered | `byte[1]` | outcome |
//! |---|---|---|
//! | 0..2 | — | retained; at most one byte |
//! | ≥2 | not `0x16` | **refused immediately**, this push |
//! | 2..22 | `0x16` | retained; at most 21 bytes |
//! | ≥22 | `0x16` | frame consumed, accumulator dropped |
//!
//! **The accumulator therefore never holds 22 bytes**, and the peak
//! allocation is one socket read plus at most 21 — a quantity the driver
//! chooses, not the server. There is no `MAX_HANDSHAKE_BYTES` constant: no
//! input could reach its check. The property the argument rests on is pinned by
//! `tests::a_key_frame_declaring_the_wrong_length_is_refused_on_arrival`,
//! which is the only thing standing between this and an unbounded buffer.
//!
//! # What this cannot do, stated rather than discovered
//!
//! - **Its survival against a real server rests on every row being right
//!   for the live build.** A row that is wrong desynchronises the
//!   stream exactly as a missing one does, which is why each row states its
//!   [`super::table::FieldSource`]. [`GameDecodeError::UnknownFormat`] stays
//!   distinguishable for a row with none.
//! - **It does not open the connection.** The address is `AtoC 9
//!   GameServerInfo`'s and arrives from transport B;
//!   a [`GameConnectHeader`] is a caller input.
//! - **It does not do the key exchange.** See the seam above.
//! - **It does not keep the asset manifest.** `408`/`406`/`407` are counted
//!   like any message it has no use for; [`super::map_join`] assembles them.
//! - **It has no timer.** `CtoS 147` is a manifest request answering
//!   `415`, not a heartbeat. The ping is server-driven: every `StoC 12` is
//!   answered with `CtoS 9` from [`GameSessionConfig::ping_reply`], as the
//!   client does. It does **not** send `CtoS 147` or `13` of its own accord.
//!
//! # Personal data
//!
//! [`GameConnectHeader`] carries the account and character GUIDs in the clear
//! and redacts them in its own `Debug`; this module holds one and adds
//! nothing. No [`GameSessionError`] variant carries a payload byte — every
//! one holds opcodes, counts and bounds — which is [`super`]'s own rule.
//! [`Phase`] and the counters are the whole of what may be logged.
//!
//! # Sources
//!
//! | Source | What was taken |
//! |---|---|
//! | **OpenTyria** `code/GameSrv.c`, `code/msgdefs.c`, `code/opcodes.h` | the **send order**, and the three `CtoS` field lists (not independent for names — see above) |
//!
//! OpenTyria is Unlicense / public domain. Nothing here is
//! copied from GWCA, GWToolbox or Headquarter.

use eden_core::Cursor;

use crate::game::build::{ProtocolBuild, UnknownBuild};
#[cfg(doc)]
use crate::game::connect::GameConnectHeader;
use crate::game::connect::{RawFrame, decode_raw_frame};
use crate::game::creation::{
    CreateCharacter, CreatedCharacter, CreationDecodeError, CreationMessage, CreationRejected,
    ProfessionPreview, STOC_CREATION_COMPLETE, STOC_CREATION_DATA_BEGIN, STOC_CREATION_DATA_END,
    STOC_CREATION_ERROR, encode_ack_creation_data_begin, encode_ack_creation_data_end,
};
use crate::game::decode::{Field, Message};
use crate::game::encode::{encode, write_opcode};
use crate::game::error::{GameDecodeError, GameEncodeError};
use crate::game::opcode::CtosOpcode;
use crate::game::stream::StreamDecoder;

pub use crate::game::config::{AUDIO_LANGUAGE, GameSessionConfig, REQUEST_PLAYERS_BLOB_LEN};
pub use crate::game::instance::MapLoad;

// The opcodes this module sequences on: `session/opcodes.rs`.
mod opcodes;
pub use opcodes::*;

// --- Outbound descriptor lists ----------------------------------------------
//
// `super::encode` takes a descriptor list from its caller. These are listed in
// the module docs' table; the encoding is `type | (param << 8)`
// (`descriptor.rs`).

/// `CtoS 145`: two one-byte integers (`0x104`: `Int`, `param = 1`) — one
/// place, [`super::ctos::send_format`].
const FIELDS_REQUEST_LANGUAGE: &[u32] = match super::ctos::send_format(CTOS_REQUEST_LANGUAGE) {
    Some(fields) => fields,
    None => &[],
};

/// `CtoS 144`: a 16-byte inline blob, then one byte (`0x1005`, `0x104`;
/// both the client's) — [`super::ctos::send_format`].
const FIELDS_READY_TO_PLAY: &[u32] = match super::ctos::send_format(CTOS_READY_TO_PLAY) {
    Some(fields) => fields,
    None => &[],
};

// --- The alphabet -----------------------------------------------------------

/// Where the connection is.
///
/// `#[non_exhaustive]` because a consumer built against an older set must
/// still render a truthful line for a phase it does not know — the rule the
/// account machine follows, for the same reason.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Phase {
    /// Nothing sent. [`GameSession::handle`] with [`Event::Connected`] moves
    /// to [`Self::Keying`].
    Connecting,
    /// The connect header and the client's public value are out; the server's
    /// 22-byte key frame is outstanding. **Everything here is cleartext.**
    Keying,
    /// RC4 is up and the opening set — 380, 390, 381, 409 — is arriving.
    InstanceHead,
    /// `CtoS 145` is out. The item stream, `153`, `427` and the manifest are
    /// arriving.
    ItemStream,
    /// `CtoS 136` is out; `405 LoadMap` is outstanding.
    SpawnRequested,
    /// **`405 LoadMap` arrived.** [`GameSession::map_load`] is populated,
    /// `CtoS 144` is out and the world is being populated.
    MapLoaded,
    /// `398 EnterWorld`. The simulation may start.
    InWorld,
    /// A creation instance: `393` arrived and `CtoS 137` is out. The unlock
    /// stream is arriving.
    CreationData,
    /// `394` arrived and `CtoS 138` is out: the create screen is open.
    /// [`GameSession::preview_profession`] and
    /// [`GameSession::create_character`] are accepted here and nowhere else.
    CreationReady,
    /// `CtoS 139` is out; `392` or `395` is outstanding.
    CreationSubmitted,
    /// `392` arrived. [`GameSession::created_character`] is populated.
    CharacterCreated,
    /// The connection is down, for any reason including a protocol error.
    Stopped,
}

/// What the driver tells the session.
///
/// `Copy`: every payload is a shared slice or nothing at all, so passing one
/// by value costs a word and keeps [`GameSession::handle`]'s signature the
/// same shape as [`crate::file::session::FileSession`]'s.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Event<'a> {
    /// The socket reached the game server. The connect header can only be
    /// written here.
    Connected,
    /// Bytes arrived. **Cleartext while [`Phase::Keying`]; already-decrypted
    /// plaintext after.** Any split is legal.
    Received(&'a [u8]),
    /// The socket closed.
    Disconnected,
}

/// What the session tells the driver.
///
/// Three send-shaped variants rather than one, because the distinction between
/// them is unrecoverable if a driver gets it wrong. See the module docs.
///
/// # Deliberately NOT `#[non_exhaustive]`, unlike [`Phase`] beside it
///
/// The attribute is left off on purpose: on this type it
/// weakens the property the three variants exist to enforce. It forces every
/// driver to write a `_ =>` arm, and a `_ =>` arm is exactly where a send
/// variant added later lands — **silently unencrypted, or silently encrypted**,
/// which is the one mistake this enum is shaped to prevent. Without it, a new
/// variant is a compile error at every driver, which is the loud failure the
/// three-way split is for.
///
/// [`Phase`] keeps the attribute and the asymmetry is the point: a consumer
/// meeting an unknown *phase* can still render a truthful line for it, so
/// tolerating one is correct. A driver meeting an unknown *action* has no
/// correct default — it must either put bytes on a wire or not — so tolerating
/// one is not.
pub enum Action {
    /// Write these bytes **without encrypting them**. The connect header and
    /// the Diffie-Hellman frame, and nothing else.
    SendClear(Vec<u8>),
    /// **Encrypt these bytes, then write them.** Everything past the key
    /// frame.
    Send(Vec<u8>),
    /// The server's masked RC4 key arrived. Key both contexts from it, then
    /// decrypt `tail` and feed it back as [`Event::Received`].
    ///
    /// `tail` is the ciphertext that shared the socket read with the key frame
    /// — the server does not wait for the client's next send, so it is the
    /// ordinary case rather than the edge one. It is handed back rather than
    /// buffered because this module holds no key and could not decrypt it.
    ServerKey {
        /// The 20 masked bytes, uninterpreted.
        mask: [u8; 20],
        /// Ciphertext that arrived behind the frame. Often empty.
        tail: Vec<u8>,
    },
    /// Close the socket.
    Disconnect,
}

impl core::fmt::Debug for Action {
    /// Hand-written so no variant prints a payload byte.
    ///
    /// [`Self::SendClear`] carries the connect header, which holds both GUIDs
    /// **in the clear before any cipher exists** — a derived `Debug` would put
    /// personal data in whatever formatted an action. [`Self::ServerKey`]
    /// carries key material.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::SendClear(bytes) => write!(f, "SendClear({} bytes)", bytes.len()),
            Self::Send(bytes) => write!(f, "Send({} bytes)", bytes.len()),
            Self::ServerKey { tail, .. } => {
                write!(
                    f,
                    "ServerKey {{ mask: [redacted], tail: {} bytes }}",
                    tail.len()
                )
            }
            Self::Disconnect => f.write_str("Disconnect"),
        }
    }
}

/// Everything that stops the session.
///
/// **No variant carries a payload byte** — opcodes, counts and bounds only,
/// which is [`super`]'s own rule and the reason its error types are all
/// `Copy`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GameSessionError {
    /// An event arrived in a phase with no transition for it.
    #[error("the game session is not in a phase that admits {what}")]
    OutOfOrder {
        /// What was attempted. A fixed string, never a value.
        what: &'static str,
    },

    /// The handshake frame was malformed. `byte[1]` must be exactly `0x16`
    /// and `byte[0]` is deliberately unchecked, because the client does not
    /// check it either.
    #[error("the server key frame is malformed")]
    HandshakeFrame,

    /// A message did not decode.
    ///
    /// **Fatal to the connection, every variant.** See the module docs'
    /// untrusted-input item 4. [`GameDecodeError::UnknownFormat`] is
    /// distinguishable from the rest and means *Eden has not listed this
    /// opcode*, not *the server is wrong*.
    #[error(transparent)]
    Decode(#[from] GameDecodeError),

    /// An outbound message could not be encoded.
    ///
    /// Reachable only from a descriptor list in this module disagreeing with
    /// the values beside it, which a test pins.
    #[error(transparent)]
    Encode(#[from] GameEncodeError),

    /// A marker message decoded, but its fields were not the shape
    /// [`super::table`] declares.
    ///
    /// Unreachable while the table and the walker agree — the walker produces
    /// fields from the same descriptor list — and present because the
    /// alternative is an `expect()` on a library path.
    #[error("StoC {opcode} decoded with an unexpected field shape")]
    FieldShape {
        /// The opcode whose fields did not match.
        opcode: u16,
    },

    /// A creation message (`392`–`395`) decoded but is not one the client
    /// would accept — in practice a `392` summary over 64 bytes, which the
    /// client refuses.
    #[error(transparent)]
    Creation(#[from] CreationDecodeError),

    /// The configured `build_id` has no known numbering ([`super::build`]).
    #[error(transparent)]
    UnknownBuild(#[from] UnknownBuild),

    /// [`GameSession::send_fieldless`] admits only `CtoS 12`/`13`.
    #[error("CtoS {opcode} is not a fieldless send the session makes for a caller")]
    NotFieldless {
        /// The refused opcode.
        opcode: u16,
    },
}

// --- The machine ------------------------------------------------------------

/// The game connection, sequenced.
///
/// Construct with [`GameSession::new`], feed [`Event`]s, move the returned
/// [`Action`]s. Holds no socket, no clock and no key.
pub struct GameSession {
    phase: Phase,
    config: GameSessionConfig,
    /// Cleartext accumulator, used only while [`Phase::Keying`].
    ///
    /// Bounded structurally rather than by a constant -- see the module docs'
    /// "Why the handshake needs no bound".
    handshake: Vec<u8>,
    /// Plaintext reassembly. Bounded structurally — see [`StreamDecoder`].
    stream: StreamDecoder,
    map_load: Option<MapLoad>,
    /// `392`'s payload, once it has arrived. Personal data; its `Debug`
    /// redacts.
    created: Option<CreatedCharacter>,
    /// The last `395`, cleared by the next [`GameSession::create_character`].
    rejection: Option<CreationRejected>,
    unhandled: u64,
    decoded: u64,
    /// The opcode of the last message that decoded — the diagnostic for a
    /// desynchronised stream, whose cause is usually the message *before*
    /// the one that failed (a wrong descriptor list consumes the wrong
    /// number of bytes and the next opcode read is garbage).
    last_opcode: Option<u16>,
}

impl core::fmt::Debug for GameSession {
    /// Hand-written: `config` holds the persistent system GUID, and the
    /// handshake and stream buffers hold plaintext; only the phase, sizes
    /// and counters are printed.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GameSession")
            .field("phase", &self.phase)
            .field("config", &self.config)
            .field("handshake_len", &self.handshake.len())
            .field("stream", &self.stream)
            .field("created", &self.created)
            .field("rejection", &self.rejection)
            .field("decoded", &self.decoded)
            .field("unhandled", &self.unhandled)
            .field("last_opcode", &self.last_opcode)
            .finish_non_exhaustive()
    }
}

impl GameSession {
    /// A session that has not connected yet, decoding in the wire numbering
    /// of its header's `build_id` ([`super::build`]).
    ///
    /// # Errors
    ///
    /// [`GameSessionError::UnknownBuild`] for an unknown build: refused, never
    /// defaulted to another build's numbering.
    pub fn new(config: GameSessionConfig) -> Result<Self, GameSessionError> {
        let build = ProtocolBuild::from_build_id(config.header.build_id)?;
        Ok(Self {
            phase: Phase::Connecting,
            config,
            handshake: Vec::new(),
            stream: StreamDecoder::for_build(build),
            map_load: None,
            created: None,
            rejection: None,
            unhandled: 0,
            decoded: 0,
            last_opcode: None,
        })
    }

    /// The opcode of the last message that decoded, if any.
    ///
    /// Read it beside a fatal [`GameDecodeError`]: with no length prefix, a
    /// descriptor list that is wrong (a `FieldSource::Headquarter` row, say)
    /// shows up as the *next* message failing, so this names the suspect.
    #[must_use]
    pub const fn last_opcode(&self) -> Option<u16> {
        self.last_opcode
    }

    /// Where the connection is.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// `405 LoadMap`'s payload, once it has arrived.
    ///
    /// `None` before [`Phase::MapLoaded`]. **Never rebuilt from a later
    /// message**: a second instance transition replays the whole load sequence
    /// on the same connection, and a caller that has already begun loading a
    /// map must not have it changed underneath. [`GameSession::reset_instance`]
    /// is the explicit way to accept a new one.
    #[must_use]
    pub const fn map_load(&self) -> Option<MapLoad> {
        self.map_load
    }

    /// The character `392` reported, once [`Phase::CharacterCreated`] is
    /// reached. The caller sends `CtoA 10` with its name on the account link.
    #[must_use]
    pub const fn created_character(&self) -> Option<&CreatedCharacter> {
        self.created.as_ref()
    }

    /// The last `395` since the last [`Self::create_character`], if any.
    #[must_use]
    pub const fn creation_rejection(&self) -> Option<CreationRejected> {
        self.rejection
    }

    /// Refuses `what` unless the session is in `phase`.
    fn require(&self, phase: Phase, what: &'static str) -> Result<(), GameSessionError> {
        if self.phase == phase {
            Ok(())
        } else {
            Err(GameSessionError::OutOfOrder { what })
        }
    }

    /// Sends the profession preview — `CtoS 96`, then seven `CtoS 132`.
    ///
    /// # Errors
    ///
    /// [`GameSessionError::OutOfOrder`] outside [`Phase::CreationReady`]; the
    /// phase is unchanged, since a screen call in the wrong state is not a
    /// protocol fault. [`GameSessionError::Encode`] is unreachable.
    pub fn preview_profession(
        &mut self,
        preview: &ProfessionPreview,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::CreationReady, "a profession preview")?;
        let sends = preview.encode(self.config.provenance)?;
        Ok(sends.into_iter().map(Action::Send).collect())
    }

    /// Sends `CtoS 139` and waits for `392` or `395`.
    ///
    /// # Errors
    ///
    /// [`GameSessionError::OutOfOrder`] outside [`Phase::CreationReady`] —
    /// including a second create while one is outstanding; the phase is
    /// unchanged. [`GameSessionError::Encode`] is unreachable.
    pub fn create_character(
        &mut self,
        request: &CreateCharacter,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::CreationReady, "a character creation")?;
        let bytes = request.encode(self.config.provenance)?;
        self.rejection = None;
        self.phase = Phase::CreationSubmitted;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 62`, the player's move order ([`super::ctos`]).
    ///
    /// # Errors
    ///
    /// [`GameSessionError::OutOfOrder`] outside [`Phase::InWorld`]; the phase
    /// is unchanged. [`GameSessionError::Encode`] is unreachable.
    pub fn move_to(
        &self,
        point: super::typed::Coord,
        plane: u32,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a move order")?;
        let bytes = super::ctos::encode_order_move_pos(point, plane, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 61`, the player's directional move ([`super::ctos`]).
    ///
    /// # Errors
    ///
    /// As [`GameSession::move_to`].
    pub fn move_dir(
        &self,
        point: super::typed::Coord,
        plane: u32,
        delta: super::typed::Coord,
        move_type: u32,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a directional move")?;
        let bytes = super::ctos::encode_order_move_dir(
            point,
            plane,
            delta,
            move_type,
            self.config.provenance,
        )?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 71`, where the player stopped ([`super::ctos`]).
    ///
    /// # Errors
    ///
    /// As [`GameSession::move_to`].
    pub fn stop_at(
        &self,
        point: super::typed::Coord,
        plane: u32,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a stop")?;
        let bytes = super::ctos::encode_order_stop(point, plane, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 64`, the player turning in place ([`super::ctos::encode_order_rotate`]).
    ///
    /// # Errors
    ///
    /// As [`GameSession::move_to`].
    pub fn order_rotate(&self, angle: f32, rate: f32) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a rotation")?;
        let bytes = super::ctos::encode_order_rotate(angle, rate, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 100`, a chat line ([`super::chat::send::encode_chat_send`]):
    /// the composed text, designator included, and the agent id of a `/`
    /// line. The text is content: nothing here logs it.
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`]; [`GameSessionError::Encode`]
    /// for a text of 138 units or more.
    pub fn send_chat(&self, agent: u32, text: &[u16]) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a chat message")?;
        let bytes = super::chat::send::encode_chat_send(agent, text, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 175`, the party signal ([`super::ctos::encode_party_signal`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn party_signal(&self, ready: bool) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a party signal")?;
        let bytes = super::ctos::encode_party_signal(ready, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 146`, the next prefetch batch
    /// ([`super::ctos::encode_request_prefetch_batch`]) under this
    /// connection's build.
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`]; `UnknownBuild` for a build
    /// whose send formats are not known; `Encode` for a mask past the bound.
    pub fn request_prefetch_batch(&self, mask: &[u8]) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a prefetch batch request")?;
        let build = super::build::SendBuild::from_build_id(self.config.header.build_id)?;
        let bytes =
            super::ctos::encode_request_prefetch_batch(mask, build, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 147`, one mission's manifest
    /// ([`super::ctos::encode_request_prefetch_manifest`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn request_prefetch_manifest(&self, mission: u16) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a prefetch manifest request")?;
        let bytes = super::ctos::encode_request_prefetch_manifest(mission, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 70 OrderSkill` or `39 OrderAttackSkill`
    /// ([`super::ctos::encode_order_skill`]): a skill cast from the bar.
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn order_skill(
        &self,
        order: super::ctos::SkillOrder,
        attack: bool,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a skill order")?;
        let bytes = super::ctos::encode_order_skill(order, attack, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// An item order (`CtoS 105`/`108`/`114`/`117`/`126`,
    /// [`super::ctos::encode_item_order`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn item_order(
        &self,
        order: super::ctos::ItemOrder,
    ) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "an item order")?;
        let bytes = super::ctos::encode_item_order(order, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 161`, inviting by name ([`super::ctos::encode_party_invite_name`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`]; a name over the bound.
    pub fn party_invite_name(&self, name: &[u16]) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a party invite")?;
        let bytes = super::ctos::encode_party_invite_name(name, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 165`, entering the mission ([`super::ctos::encode_select_mission`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn party_select_mission(&self, selection: u32) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a mission start")?;
        let bytes = super::ctos::encode_select_mission(selection, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 99 AbortRequest`, the cinematic skip button
    /// ([`super::ctos::encode_cinematic_abort`]). The caller sends it only on
    /// the player's own skip, never automatically.
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn cinematic_abort(&self) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a cinematic skip")?;
        let bytes = super::ctos::encode_cinematic_abort(self.config.provenance);
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 155`, the party's hard mode ([`super::ctos::encode_hard_mode`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn party_hard_mode(&self, on: bool) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a hard mode toggle")?;
        let bytes = super::ctos::encode_hard_mode(on, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 169`, removing a member ([`super::ctos::encode_party_remove`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn party_remove(&self, player: u32) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a party kick")?;
        let bytes = super::ctos::encode_party_remove(player, self.config.provenance)?;
        Ok(vec![Action::Send(bytes)])
    }

    /// `CtoS 162`, leaving the party ([`super::ctos::encode_party_leave`]).
    ///
    /// # Errors
    ///
    /// `OutOfOrder` outside [`Phase::InWorld`].
    pub fn party_leave(&self) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::InWorld, "a party leave")?;
        Ok(vec![Action::Send(super::ctos::encode_party_leave(
            self.config.provenance,
        ))])
    }

    /// A fieldless `CtoS` for the composition root: `12`/`13` only, the view
    /// tracker's notices ([`super::ctos`]). No timer here sends them.
    ///
    /// # Errors
    ///
    /// [`GameSessionError::NotFieldless`]; `OutOfOrder` outside [`Phase::InWorld`].
    pub fn send_fieldless(&self, opcode: u16) -> Result<Vec<Action>, GameSessionError> {
        let stalled = match CtosOpcode::from_code(opcode) {
            Some(CtosOpcode::ViewStalled) => true,
            Some(CtosOpcode::ViewResumed) => false,
            _ => return Err(GameSessionError::NotFieldless { opcode }),
        };
        self.require(Phase::InWorld, "a view stall notice")?;
        let bytes = super::ctos::encode_view_stall(stalled, self.config.provenance);
        Ok(vec![Action::Send(bytes)])
    }

    /// The player's text language from now on: what a `CtoS 145` still to
    /// come names, and `CtoS 148` at once with the connection up, while the
    /// map loads too. `None` is a language the client never tells: `145`
    /// names English and nothing goes out.
    ///
    /// # Errors
    ///
    /// [`GameSessionError::Encode`], unreachable for one `u8`.
    pub fn set_language(&mut self, language: Option<u8>) -> Result<Vec<Action>, GameSessionError> {
        self.config.language = language.unwrap_or(0);
        let Some(language) = language else {
            return Ok(Vec::new());
        };
        match self.phase {
            Phase::Connecting | Phase::Keying | Phase::Stopped => Ok(Vec::new()),
            Phase::InstanceHead
            | Phase::ItemStream
            | Phase::SpawnRequested
            | Phase::MapLoaded
            | Phase::InWorld
            | Phase::CreationData
            | Phase::CreationReady
            | Phase::CreationSubmitted
            | Phase::CharacterCreated => {
                let order = super::ctos::GameOrder::SetLanguage { language };
                let bytes = super::ctos::encode_game_order(order, self.config.provenance)?;
                Ok(vec![Action::Send(bytes)])
            }
        }
    }

    /// Leaving the game server: `CtoS 8` alone, as the client's game leave
    /// sends it with the connection up. The phase stays: the server's close
    /// (`397`, `421` or the socket) stops the session, and the driver bounds
    /// the wait (retail arms a 4 s timer, then disconnects itself).
    ///
    /// Before the keys there is no cipher to say it with: `[Disconnect]`,
    /// as retail does when not connected. Assumed: retail counts as connected
    /// once keyed. Stopped: nothing.
    #[must_use]
    pub fn leave(&self) -> Vec<Action> {
        match self.phase {
            Phase::Stopped => Vec::new(),
            Phase::Connecting | Phase::Keying => vec![Action::Disconnect],
            Phase::InstanceHead
            | Phase::ItemStream
            | Phase::SpawnRequested
            | Phase::MapLoaded
            | Phase::InWorld
            | Phase::CreationData
            | Phase::CreationReady
            | Phase::CreationSubmitted
            | Phase::CharacterCreated => vec![Action::Send(super::ctos::encode_disconnect(
                self.config.provenance,
            ))],
        }
    }

    /// How many decoded messages this module had no use for.
    ///
    /// **Not an error count**, and it is normally the large one: this module
    /// acts on only twelve opcodes. See the module docs' untrusted-input item
    /// 5.
    #[must_use]
    pub const fn unhandled(&self) -> u64 {
        self.unhandled
    }

    /// How many messages decoded in total, handled or not.
    #[must_use]
    pub const fn decoded(&self) -> u64 {
        self.decoded
    }

    /// Accepts a fresh instance handover, discarding the previous
    /// [`map_load`](Self::map_load).
    ///
    /// A zone-out replays `380 → … → 398` on the same connection. A caller that
    /// has finished with the current instance calls this; nothing on the wire
    /// does it implicitly, which is the point.
    pub fn reset_instance(&mut self) {
        self.map_load = None;
        self.created = None;
        self.rejection = None;
        if self.phase != Phase::Stopped {
            self.phase = Phase::InstanceHead;
        }
    }

    /// Advances the machine.
    ///
    /// # Errors
    ///
    /// [`GameSessionError`]. **Every variant is terminal**, and the phase is
    /// [`Phase::Stopped`] on return: with no length prefix there is no way to
    /// skip a message that failed, so a caller that sees an error tears the
    /// connection down. That is the client's own behaviour.
    pub fn handle(&mut self, event: Event<'_>) -> Result<Vec<Action>, GameSessionError> {
        self.handle_observed(event, &mut |_| {})
    }

    /// [`Self::handle`], showing every decoded message to `observe` first.
    ///
    /// A visitor because a returned collection cannot hold a [`Message`]: it
    /// borrows the reassembly buffer inside `self`. The world lives above
    /// this crate, so the session does not keep what it shows;
    /// [`super::typed::GameMessage::from_message`] turns a message into owned
    /// plain data inside the closure. Every message is shown, handled or not,
    /// in wire order, before the machine acts on it.
    ///
    /// # Errors
    ///
    /// As [`Self::handle`].
    pub fn handle_observed(
        &mut self,
        event: Event<'_>,
        observe: &mut dyn FnMut(&Message<'_>),
    ) -> Result<Vec<Action>, GameSessionError> {
        let result = match event {
            Event::Connected => self.on_connected(),
            Event::Received(bytes) => self.on_received(bytes, observe),
            Event::Disconnected => {
                self.phase = Phase::Stopped;
                Ok(Vec::new())
            }
        };
        if result.is_err() {
            self.phase = Phase::Stopped;
        }
        result
    }

    /// The connect header and the Diffie-Hellman frame, both cleartext.
    fn on_connected(&mut self) -> Result<Vec<Action>, GameSessionError> {
        self.require(Phase::Connecting, "a connection")?;
        let header = self.config.header.to_bytes().to_vec();
        let frame = RawFrame::ClientPublic(&self.config.client_public).to_bytes()?;
        self.phase = Phase::Keying;
        Ok(vec![Action::SendClear(header), Action::SendClear(frame)])
    }

    fn on_received(
        &mut self,
        bytes: &[u8],
        observe: &mut dyn FnMut(&Message<'_>),
    ) -> Result<Vec<Action>, GameSessionError> {
        match self.phase {
            Phase::Keying => self.on_keying_bytes(bytes),
            Phase::InstanceHead
            | Phase::ItemStream
            | Phase::SpawnRequested
            | Phase::MapLoaded
            | Phase::InWorld
            | Phase::CreationData
            | Phase::CreationReady
            | Phase::CreationSubmitted
            | Phase::CharacterCreated => {
                self.stream.push(bytes);
                self.drain(observe)
            }
            Phase::Connecting | Phase::Stopped => Err(GameSessionError::OutOfOrder {
                what: "inbound bytes",
            }),
        }
    }

    /// The end of the cleartext.
    ///
    /// The frame may arrive in any number of pieces and bytes behind it are
    /// already ciphertext; both are handled rather than assumed away.
    fn on_keying_bytes(&mut self, bytes: &[u8]) -> Result<Vec<Action>, GameSessionError> {
        self.handshake.extend_from_slice(bytes);
        let mut cursor = Cursor::new(&self.handshake);
        let mask = match decode_raw_frame(&mut cursor) {
            Ok(RawFrame::ServerKey(mask)) => mask,
            // Truncated: a genuine prefix of the one 22-byte frame, and never
            // an unbounded one. See "Why the handshake needs no bound".
            Err(GameDecodeError::Cursor(_)) => return Ok(Vec::new()),
            // Everything else is a malformed frame -- INCLUDING a successful
            // decode that is not a `ServerKey`. `decode_raw_frame` refuses a
            // `ClientPublic` inbound and `RawFrame` is `#[non_exhaustive]`, so
            // that half is unreachable today; it is refused rather than
            // ignored so a future variant cannot silently key this connection
            // from the wrong frame.
            Ok(_) | Err(_) => return Err(GameSessionError::HandshakeFrame),
        };

        let consumed = cursor.position();
        let tail = self.handshake.get(consumed..).unwrap_or_default().to_vec();
        self.handshake = Vec::new();
        self.phase = Phase::InstanceHead;
        let mut actions = vec![Action::ServerKey { mask, tail }];
        // Retail queues `CtoS 10` and `11` right after keying, before it has
        // handled any server message. After `ServerKey` in the batch, so a
        // driver enciphers them.
        if let Some(report) = &self.config.hardware_report {
            actions.push(Action::Send(report.encode(self.config.provenance)?));
        }
        if let Some(report) = &self.config.platform_report {
            actions.push(Action::Send(report.encode(self.config.provenance)?));
        }
        Ok(actions)
    }

    /// Decodes every whole message the plaintext buffer holds.
    ///
    /// Messages behind a `421` or `397` in the same read are shown to
    /// `observe` (the client handles them too: `153 MissionUnlock` follows a
    /// `421`) but neither sequenced nor answered: the connection is closing.
    /// One that does not decode there ends the read, not in an error.
    fn drain(
        &mut self,
        observe: &mut dyn FnMut(&Message<'_>),
    ) -> Result<Vec<Action>, GameSessionError> {
        let mut out = Vec::new();
        loop {
            let (opcode, step) = match self.stream.next_message() {
                Some(Ok(message)) => {
                    observe(&message);
                    let step = if self.phase == Phase::Stopped {
                        Inbound::Other
                    } else {
                        Self::classify(&message)?
                    };
                    (message.opcode(), step)
                }
                Some(Err(_)) if self.phase == Phase::Stopped => break,
                Some(Err(err)) => return Err(err.into()),
                // "Need more bytes", never end-of-stream: this protocol has no
                // end-of-stream marker.
                None => break,
            };
            self.decoded = self.decoded.saturating_add(1);
            self.last_opcode = Some(opcode);
            out.append(&mut self.apply(step)?);
        }
        Ok(out)
    }

    /// Reduces one decoded message to what the machine acts on.
    ///
    /// Decoding happens **here, once, on arrival**, so no borrowed wire slice
    /// outlives the call and the machine can mutate itself afterwards — the
    /// same reason `eden-client`'s session machine owns its `Inbound`.
    fn classify(message: &Message<'_>) -> Result<Inbound, GameSessionError> {
        let opcode = message.opcode();
        match opcode {
            STOC_MAP_DATA => Ok(Inbound::OpeningSetComplete),
            STOC_START_LOCATION => Ok(Inbound::StartLocation),
            STOC_LOAD_MAP => Ok(Inbound::LoadMap(Self::read_load_map(message)?)),
            STOC_RECONNECT => Ok(Inbound::Reconnect(Self::read_reconnect(message)?)),
            STOC_ENTER_WORLD => Ok(Inbound::EnterWorld),
            STOC_DISCONNECT => Ok(Inbound::ServerEnded),
            STOC_REDIRECT => Ok(Inbound::Redirected),
            STOC_PING_REQUEST => Ok(Inbound::PingRequest),
            STOC_CREATION_COMPLETE
            | STOC_CREATION_DATA_BEGIN
            | STOC_CREATION_DATA_END
            | STOC_CREATION_ERROR => match CreationMessage::from_message(message)? {
                Some(CreationMessage::DataBegin) => Ok(Inbound::CreationDataBegin),
                Some(CreationMessage::DataEnd) => Ok(Inbound::CreationDataEnd),
                Some(CreationMessage::Complete(created)) => Ok(Inbound::CreationComplete(created)),
                Some(CreationMessage::Rejected(rejected)) => Ok(Inbound::CreationError(rejected)),
                None => Err(GameSessionError::FieldShape { opcode }),
            },
            _ => Ok(Inbound::Other),
        }
    }

    /// `405`, through [`MapLoad::from_fields`].
    fn read_load_map(message: &Message<'_>) -> Result<MapLoad, GameSessionError> {
        MapLoad::from_fields(&message.fields).ok_or(GameSessionError::FieldShape {
            opcode: STOC_LOAD_MAP,
        })
    }

    /// `420`'s `405` half: fields 6–10 and the trailer (13; the name, 11, sits
    /// between them).
    fn read_reconnect(message: &Message<'_>) -> Result<MapLoad, GameSessionError> {
        let shape = GameSessionError::FieldShape {
            opcode: STOC_RECONNECT,
        };
        let [_, _, _, _, _, _, f0, f1, f2, f3, f4, _, trailer] = message.fields.as_slice() else {
            return Err(shape);
        };
        MapLoad::from_fields(&[*f0, *f1, *f2, *f3, *f4, *trailer]).ok_or(shape)
    }

    /// Applies one classified message. **This is the sequencing.**
    fn apply(&mut self, inbound: Inbound) -> Result<Vec<Action>, GameSessionError> {
        match inbound {
            Inbound::OpeningSetComplete if self.phase == Phase::InstanceHead => {
                let bytes = self.encode_request_language()?;
                self.phase = Phase::ItemStream;
                Ok(vec![Action::Send(bytes)])
            }
            Inbound::StartLocation if self.phase == Phase::ItemStream => {
                let bytes = self.encode_ack_aggregate();
                self.phase = Phase::SpawnRequested;
                Ok(vec![Action::Send(bytes)])
            }
            Inbound::LoadMap(load) if self.phase == Phase::SpawnRequested => {
                self.map_load = Some(load);
                let bytes = self.encode_ready_to_play()?;
                self.phase = Phase::MapLoaded;
                Ok(vec![Action::Send(bytes)])
            }
            // `420`: the opening set, the spawn and the character in one: the
            // client loads the map directly, so no `145` / `136` / `144` goes
            // out; `398` follows.
            Inbound::Reconnect(load) if self.phase == Phase::InstanceHead => {
                self.map_load = Some(load);
                self.phase = Phase::MapLoaded;
                Ok(Vec::new())
            }
            Inbound::EnterWorld if self.phase == Phase::MapLoaded => {
                self.phase = Phase::InWorld;
                Ok(Vec::new())
            }
            Inbound::ServerEnded => {
                self.phase = Phase::Stopped;
                Ok(vec![Action::Disconnect])
            }
            // `421`: the client leaves this instance in the same tick: `CtoS 8`
            // is sent and flushed on this connection, then the next instance is
            // joined. Retail then waits up to 4 s for the server's close; Eden
            // closes at once — the next connection is already under way either
            // way.
            Inbound::Redirected => {
                self.phase = Phase::Stopped;
                Ok(vec![
                    Action::Send(super::ctos::encode_disconnect(self.config.provenance)),
                    Action::Disconnect,
                ])
            }
            // The ping request: answered in every keyed phase
            // with `CtoS 9 {rate, gamepad}` (`super::ctos`).
            Inbound::PingRequest => Ok(vec![Action::Send(super::ctos::encode_ping_reply(
                self.config.ping_reply,
                self.config.provenance,
            )?)]),
            Inbound::CreationDataBegin
            | Inbound::CreationDataEnd
            | Inbound::CreationComplete(_)
            | Inbound::CreationError(_) => Ok(self.apply_creation(inbound)),
            // Every marker arriving in a phase that does not expect it, and
            // every opcode this module does not act on. Counted, never fatal
            // — see the module docs' untrusted-input item 5.
            Inbound::OpeningSetComplete
            | Inbound::StartLocation
            | Inbound::LoadMap(_)
            | Inbound::Reconnect(_)
            | Inbound::EnterWorld
            | Inbound::Other => {
                self.unhandled = self.unhandled.saturating_add(1);
                Ok(Vec::new())
            }
        }
    }

    /// The creation instance's four markers. See the module docs'
    /// "character-creation instance" for each edge's reading. A marker in any
    /// other phase is counted, as in [`Self::apply`].
    fn apply_creation(&mut self, inbound: Inbound) -> Vec<Action> {
        match (inbound, self.phase) {
            (Inbound::CreationDataBegin, Phase::InstanceHead) => {
                self.phase = Phase::CreationData;
                vec![Action::Send(encode_ack_creation_data_begin(
                    self.config.provenance,
                ))]
            }
            (Inbound::CreationDataEnd, Phase::CreationData) => {
                self.phase = Phase::CreationReady;
                vec![Action::Send(encode_ack_creation_data_end(
                    self.config.provenance,
                ))]
            }
            // `153 MissionUnlock` comes between `CtoS 139` and `392`. It
            // decodes (Headquarter grade), so this arm is reachable.
            (Inbound::CreationComplete(created), Phase::CreationSubmitted) => {
                self.created = Some(created);
                self.phase = Phase::CharacterCreated;
                Vec::new()
            }
            (Inbound::CreationError(rejected), Phase::CreationSubmitted) => {
                self.rejection = Some(rejected);
                self.phase = Phase::CreationReady;
                Vec::new()
            }
            _ => {
                self.unhandled = self.unhandled.saturating_add(1);
                Vec::new()
            }
        }
    }

    /// `CtoS 145 {u8, u8}`. See the module docs' table.
    fn encode_request_language(&self) -> Result<Vec<u8>, GameSessionError> {
        let mut out = Vec::new();
        encode(
            &mut out,
            CTOS_REQUEST_LANGUAGE,
            FIELDS_REQUEST_LANGUAGE,
            &[
                Field::Int(u32::from(self.config.language)),
                Field::Int(u32::from(AUDIO_LANGUAGE)),
            ],
            self.config.provenance,
        )?;
        Ok(out)
    }

    /// `CtoS 136`. **The whole message is its opcode word**, so this needs no
    /// descriptor list and cannot fail.
    fn encode_ack_aggregate(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(2);
        write_opcode(&mut out, CTOS_ACK_AGGREGATE, self.config.provenance);
        out
    }

    /// `CtoS 144 {blob(16), u8}`. See the module docs' table.
    fn encode_ready_to_play(&self) -> Result<Vec<u8>, GameSessionError> {
        let mut out = Vec::new();
        encode(
            &mut out,
            CTOS_READY_TO_PLAY,
            FIELDS_READY_TO_PLAY,
            &[
                Field::Blob(&self.config.request_players_blob),
                Field::Int(u32::from(self.config.request_players_byte)),
            ],
            self.config.provenance,
        )?;
        Ok(out)
    }
}

/// One inbound message reduced to what the machine acts on.
///
/// Owned rather than borrowed so the plaintext buffer's borrow ends before the
/// machine mutates itself.
#[derive(Debug)]
enum Inbound {
    /// `409 MapData`, the last of the opening set.
    OpeningSetComplete,
    /// `427 StartLocation`.
    StartLocation,
    /// `405 LoadMap`.
    LoadMap(MapLoad),
    /// `420 Reconnect`'s `405` half.
    Reconnect(MapLoad),
    /// `398 EnterWorld`.
    EnterWorld,
    /// `397 Disconnect`.
    ServerEnded,
    /// `421 Redirect`.
    Redirected,
    /// `12 PingRequest`.
    PingRequest,
    /// `393 CreationDataBegin`.
    CreationDataBegin,
    /// `394 CreationDataEnd`.
    CreationDataEnd,
    /// `392 CreationComplete`.
    CreationComplete(CreatedCharacter),
    /// `395 CreationError`.
    CreationError(CreationRejected),
    /// Every other registered opcode.
    Other,
}

/// The message name for each opcode this module sequences on.
///
/// Exposed so the check below is a property of the module rather than of its
/// test file: a reader can ask which name a constant claims.
#[must_use]
pub fn sequencing_opcodes() -> [(u16, &'static str); 11] {
    [
        (STOC_PING_REQUEST, "PingRequest"),
        (STOC_CHAPTER_MASK, "ChapterMask"),
        (STOC_CONFIG_END, "ConfigEnd"),
        (STOC_CHARACTER, "Character"),
        (STOC_MAP_DATA, "MapData"),
        (STOC_START_LOCATION, "StartLocation"),
        (STOC_LOAD_MAP, "LoadMap"),
        (STOC_RECONNECT, "Reconnect"),
        (STOC_ENTER_WORLD, "EnterWorld"),
        (STOC_DISCONNECT, "Disconnect"),
        (STOC_REDIRECT, "Redirect"),
    ]
}

#[cfg(test)]
mod tests;
