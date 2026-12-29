//! The session machine: `portal → account link → pregame`, as a pure state
//! machine over byte buffers.
//!
//! Eden has two machines, and the only path
//! from this one back into bootstrap is a process restart. [`crate::image`] is
//! the bootstrap half; this is the session half, and it is **cyclic**: the
//! account link is not a phase passed through and closed, so
//! [`SessionState::Pregame`] is a state the machine re-enters rather than a
//! terminal one.
//!
//! # The login edges
//!
//! The edge numbers below index the login sequence (nineteen edges). This module
//! implements edges 7–17 and 19 directly and takes edges 1–6 as *events*; see
//! "What is not here" below. Edge 18, Play, is [`play`]'s.
//!
//! # Sans-IO, and that is the property rather than a style preference
//!
//! Nothing here opens a socket, resolves a name, reads a clock or draws a
//! random byte. [`Session::handle`] takes bytes and returns
//! [`Directive`]s; a driver moves them. The load-bearing property is
//! that login is a pure state machine over byte buffers with no server, and the
//! whole of this module's test suite is that property being true: it drives the
//! link from `Connected` to `Pregame` with synthesised server bytes and a fixed
//! exponent, and **no test in this file opens a socket** (nothing dials out).
//!
//! ```text
//!   socket bytes ──▶ SessionCiphers::decrypt_inbound ──▶ plaintext buffer
//!                    (eden-account, byte-wise) (here)
//!                                                             │
//!                                       AtoC::decode ◀────────┘
//!                                            │
//!                                            ▼
//!                                     PregameCharacters
//! ```
//!
//! # Three properties of the link a naive driver gets wrong
//!
//! Each one is a line of code here:
//!
//! 1. **The link is a subscription feed, so an unwanted opcode is normal
//!    traffic and not an error.** Many more `AtoC` opcodes arrive over the login
//!    route than the pregame path wants. So [`SessionState::Pregame`] is entered
//!    when the **transaction completes** (edge 15), never when "the messages I
//!    wanted have arrived", and a decoded opcode with no handler is dropped and
//!    counted ([`Session::dropped_messages`]) rather than logged per occurrence.
//! 2. **The decoder must be resumable across arbitrary byte splits.**
//!    The framing has *"no length prefix, no delimiter, no per-message header,
//!    no batching envelope"*. This module keeps a plaintext buffer and
//!    **re-runs `AtoC::decode` from the message start** when more bytes arrive,
//!    consuming the prefix on success — resumption by restart, not by
//!    suspension, which is what lets `msg` stay a pure decoder. The buffer is
//!    bounded by [`MAX_MESSAGE_BYTES`] and not by the socket.
//! 3. **Nothing here does framing inside the cipher.** The RC4 contexts
//!    advance monotonically over received bytes and never look at message
//!    extent; the decoder runs over plaintext and never looks at keystream
//!    position. The two handshake frames of edges 9 and 10 are the only framed
//!    things on this connection and they are entirely in the clear.
//!
//! # What is not here
//!
//! - **Leg A's six HTTPS endpoints** (edges 1–6) are `eden-portal`'s. Its
//!   result enters as [`SessionEvent::PortalSignedIn`] or
//!   [`SessionEvent::PortalBlocked`].
//! - **The socket and the heartbeat's clock.** [`flow::Flow`] drives this
//!   machine: it carries out each [`Directive`] over a
//!   [`flow::AuthTransport`].
//! - **The live inputs.** [`LinkConfig`] takes the build id, the key blob,
//!   the exponent and the machine id from the caller;
//!   [`live_link_config_with`] assembles them.
//!
//! # Personal data
//!
//! `eden_account`'s canonical redaction table (its crate docs) governs, and
//! three of its rows pass through this module:
//!
//! - **Character names are rendered and never logged.** They reach
//!   [`CharacterCard::name`] as a [`CharacterName`], which has no accessor.
//!   No [`SessionError`] carries one, no `tracing` call site here takes one,
//!   and no test in this file uses a real one.
//! - **The OS-scope pair — `userName`, `computerName` — is supplied by the
//!   caller and is never read from the OS here**.
//!   That keeps the privacy choice a one-site lookup.
//! - **Key material** — the exponent and the RC4 state — is held in
//!   `eden-account`'s types, whose `Debug` impls are hand-written to print
//!   nothing. [`Session`]'s own `Debug` is hand-written for the same reason
//!   plus one of its own: it holds character names in the clear (below).
//!
//! ## The one thing this module holds in the clear, and why
//!
//! `CtoA 10 CharacterSelect` (and `CtoA 7 CharacterDelete`) identifies a
//! character **by name** — the protocol
//! offers no other key, and `AtoC 7`'s `Guid` is not accepted.
//! So selecting a character requires reading a
//! name back out, and [`CharacterName`] deliberately has no accessor: that
//! accessor would be the likeliest leak path on this whole route.
//!
//! **The resolution is that this module keeps its own private `Vec<String>`
//! and [`Session::select_character`] and [`Session::delete_character`] take
//! an index, not a name.** The name
//! never leaves the module in a readable form, no accessor is added to
//! [`CharacterName`], and `Session`'s `Debug` cannot print the vector because
//! it is hand-written. It is a duplicate of a value, which is a real cost;
//! it is the smaller cost of the two.

use std::cell::Cell;
use std::fmt;
use std::time::Duration;

use eden_account::crypto::{CryptoError, DhParams, KeyExchange, SessionCiphers};
use eden_account::msg::atoc::{AccountInfo, CharacterListData, RedirectClientResponse};
use eden_account::msg::ctoa::{
    AccountLoginPortal, CharacterDelete, CharacterRename, CharacterSelect, SendText, Unnamed1,
    Unnamed2,
};
use eden_account::msg::handshake::{
    HandshakeError, ServerRawFrame, auth_connect_header, client_public_frame, decode_server_raw,
};
use eden_account::msg::summary::SummaryRecord;
use eden_account::msg::{
    AtoC, AtoCError, CharacterSummary, CharacterSummaryError, CtoA, CtoAError, GameToken, Guid,
    NET_SUCCESS, UserId,
};
use eden_assets::composite::PieceDye;
use eden_core::Cursor;
use eden_core::journal::{
    JournalDirection, JournalEntry, JournalHandling, JournalLink, JournalSink,
};
use eden_portal::{Blocked, SignedIn};

use crate::args::CharacterName;
use crate::friends::FriendEvent;
use crate::pregame::{CharacterCard, PregameCharacters};

// --- Wire constants (edges 11, 19) ------------------------------------------

/// Player status "offline", sent before the disconnect on edge 19.
///
/// Assumed, from `ctoa`'s note: the client sends `1` immediately after login
/// and `0` before logout.
const PLAYER_STATUS_OFFLINE: u32 = 0;

/// `CtoA 56`'s character name is a `wstr[20]`: fewer than 20 UTF-16 units.
const LOGIN_NAME_BOUND: usize = 20;

/// The heartbeat interval, a 120.00001 s timer.
///
/// A driver arms this on [`Directive::ArmHeartbeat`] and answers with
/// [`SessionEvent::PingDue`]. The clock is deliberately not here: a machine
/// that read one could not be tested deterministically.
// Seconds on purpose: the client re-arms a 120.00001 s timer.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(120);

/// How many buffered plaintext bytes may fail to yield one message before the
/// stream is declared desynchronised.
///
/// **A bound on the largest message, not on the socket** — the retained
/// remainder is one incomplete message, so bounding the message bounds the
/// buffer.
///
/// **This is a backstop, and it is deliberately unreachable today.** No `AtoC`
/// message can exceed the sum of its descriptors' reserves, and the largest
/// reserve in the whole recv table is 4,096 bytes (`atoc`'s
/// `BLOB_4K_RESERVE`), so the largest possible remainder is around 4 KiB and
/// nothing a server sends can grow this buffer past 16 KiB. The check exists
/// because that is a property of *today's* recv table: a message registered
/// later with a larger reserve, or a decoder change, would otherwise turn a
/// server-controlled length into an unbounded allocation with nothing between
/// it and `Vec::extend_from_slice`. It is not exercised by any test below,
/// and `tests::a_truncated_message_is_retained_and_completed` is what pins
/// the behaviour that makes it unreachable.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;

/// Every encrypted `CtoA` send carries the `0x8000` provenance bit.
///
/// Retail sends `0x8000 | opcode` on *every* send, including the first. It is
/// not a per-send sequence.
///
/// The raw handshake frames of edges 8–10 bypass this entirely: they are raw
/// socket writes and carry no opcode word.
const PROVENANCE: bool = true;

// --- Configuration: `link_config.rs` ----------------------------------------

mod link_config;
pub use link_config::{
    ExeInputsError, ExeLinkInputs, HostNameError, LinkConfig, LinkConfigError, LiveSources,
    live_link_config_with,
};
mod machine_id;
pub use machine_id::{MachineIdError, SYSTEM_GUID_RECORD_LEN, load_or_create_machine_id};

// --- The machine's alphabet -------------------------------------------------

/// Where the session is.
///
/// # There are two state vocabularies in this crate, and that is the design
///
/// [`crate::image::Phase`] is the **bootstrap** machine's — `Connecting`,
/// `Index`, `Downloading`, `Complete` — and this is the **session**
/// machine's. They are deliberately separate types with deliberately
/// different names, and unifying them would be the defect rather than the
/// tidy-up.
///
/// The reason: bootstrap and session are **two
/// machines, not two phases of one**: bootstrap runs once and terminates, the
/// session is cyclic, and a process restart is the only path back. One enum
/// spanning both would merge in code exactly what the architecture split by
/// design — and it would have to carry, in every match, states the other
/// machine can never be in. **Two vocabularies for two machines is not
/// duplication.** This paragraph exists so that is not rediscovered as an
/// inconsistency later.
///
/// # The two blocked cases wrap `eden_portal`'s type
///
/// `AwaitSecondFactor` and `AwaitAccountChoice` are not separate states.
/// **The merge stands on the three reasons below.** Here they are **one**
/// variant,
/// [`Self::PortalBlocked`], carrying `eden_portal`'s own [`Blocked`]. Those
/// two are `blocked_on` modifiers in the client-state vocabulary rather
/// than failures, they are already modelled once in `eden_portal::flow` with
/// their `EDEN-3204` / `EDEN-3208` codes, and re-declaring them would be the
/// two-copies-of-one-fact shape. They are states at all only
/// because a headless driver must park somewhere.
///
/// **Nothing on this route has yet needed to express something [`Blocked`]
/// cannot.** If one appears it is added beside this variant, saying what it
/// is — never by restating what [`Blocked`] already says.
///
/// # No sequence number and no timestamp
///
/// A status needs a monotonic `seq` and an emission-time stamp. **Neither is
/// here, and neither is this machine's to produce**: a machine that reads a
/// clock is not the pure state machine over byte buffers this module's design
/// rests on, and it is exactly that absence that makes this module's tests
/// deterministic. The driver stamps both, at emission, from the same clock it
/// already owns for the heartbeat — the seam `eden_portal::Clock` sets for the
/// same reason.
///
/// `#[non_exhaustive]`: a consumer built against an older set must still
/// render a truthful line for a state it does not know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum SessionState {
    /// Leg A is running. Edges 1, 2, 4, 6.
    PortalSignIn,
    /// Leg A is parked on a human. Edges 3 and 5; **not a failure**.
    PortalBlocked(Blocked),
    /// A TCP connection to the auth server is being opened. Edge 7.
    LinkConnecting,
    /// The connect header and the client public value are sent; the server's
    /// key frame is outstanding. Edge 8 done, edge 9 done, edge 10 pending.
    ///
    /// **Everything up to and including the server's frame is cleartext.**
    LinkKeying,
    /// RC4 is keyed in both directions and `{1, 2}` are sent. Edge 10 done;
    /// the login waits for the first `AtoC 1` (`retail.rs`, the `AtoC 1` gate).
    LinkEncrypted,
    /// `{0, 35, 56}` are on the wire and the login transaction is outstanding. Edges 12,
    /// 13, 14 — the character records and the account info accumulate here.
    AccountLoginSent,
    /// The login transaction completed successfully. Edge 15.
    ///
    /// **Re-entered, not terminal** — edge 17 comes back here.
    Pregame,
    /// `CtoA 10` is on the wire. Edge 16.
    CharacterSelectSent,
    /// `CtoA 7` is on the wire and its `AtoC 3` is outstanding. Left for
    /// [`Self::Pregame`] on either outcome: a refused delete is not terminal.
    ///
    /// The client disables the whole screen for this span,
    /// so nothing else can be asked of it; here a selection or a second
    /// delete is [`SessionError::OutOfOrder`].
    CharacterDeleteSent,
    /// `CtoA 41` for the character-creation instance is on the wire; `AtoC 9`
    /// is outstanding. See [`creation`].
    CreationInstanceRequested,
    /// `AtoC 9` arrived and [`Directive::ConnectGame`] went out: the creation
    /// runs on the game link, and this link waits for the created character.
    CreationInstance,
    /// A Play's `CtoA 41` is on the wire; `AtoC 9` is outstanding. See [`play`].
    PlayInstanceRequested,
    /// A Play's `AtoC 9` arrived and [`Directive::ConnectGame`] went out.
    PlayInstance,
    /// `CtoA 28 AccessKeyGetType` is on the wire,
    /// with no account login ([`access_key`]).
    AccessKeyCheckSent,
    /// The key check's answer arrived ([`Session::take_access_key_outcome`]);
    /// the link stays up for account creation's next send.
    AccessKeyChecked,
    /// `CtoA 14` and `CtoA 13` are sent; the socket close is outstanding.
    /// Edge 19.
    LinkClosing,
    /// The link is down. The only path back to bootstrap is a process
    /// restart.
    Stopped,
}

/// What the driver tells the machine.
#[derive(Debug)]
#[non_exhaustive]
pub enum SessionEvent<'a> {
    /// Leg A parked on a human. Edges 3 and 5.
    PortalBlocked(Blocked),
    /// Leg A produced its `(userId, gameToken)` pair. Edge 6.
    PortalSignedIn(SignedIn),
    /// The socket reached the auth server. Edge 8's trigger — the only place
    /// the connect header can be written.
    Connected,
    /// Bytes arrived. Cleartext while [`SessionState::LinkKeying`], RC4 after.
    ///
    /// **Any split is legal** — see the module docs' property 2.
    Received(&'a [u8]),
    /// The heartbeat timer fired. `timestamp` is retail's
    /// OS millisecond time `| 1`; the driver owns the clock.
    PingDue {
        /// The client timestamp, low bit set so it is never zero.
        timestamp: u32,
    },
    /// The socket closed, for any reason.
    Disconnected,
}

/// What the machine tells the driver.
///
/// Deliberately small: four verbs and a byte run. Anything richer would be
/// this module knowing something about transports, which is exactly the
/// confinement the crate boundaries protect.
#[non_exhaustive]
pub enum Directive {
    /// Open a TCP connection to the auth server and report
    /// [`SessionEvent::Connected`].
    ///
    /// **No address is carried.** The client uses
    /// the auth server's name and port, but a name is resolved by the transport
    /// and this crate may not name one.
    Connect,
    /// Put these bytes on the wire, in order. Already framed and, past edge
    /// 10, already encrypted.
    Send(Vec<u8>),
    /// Nagling disabled on the connection — retail disables Nagling immediately
    /// after opcodes 1 and 2.
    DisableNagling,
    /// Start the [`HEARTBEAT_INTERVAL`] timer.
    ///
    /// **Armed on the connection's first `AtoC 1`, as retail does**
    /// (the auth server's register response), with the first ping already in that step's write.
    /// The server does send `AtoC 1`.
    ArmHeartbeat,
    /// Close the socket.
    Disconnect,
    /// Open the game link `AtoC 9` names — the handoff to the game server. The
    /// driver builds the game connect header from it; this crate names no
    /// game-link type.
    ConnectGame(RedirectClientResponse),
}

impl fmt::Debug for Directive {
    /// Hand-written so [`Self::Send`] prints a length and not a payload. The
    /// bytes are the encrypted `CtoA 56` on one edge — the bearer token and
    /// the account identifier — and a derived `Debug` would put them in
    /// whatever formatted a directive.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect => f.write_str("Connect"),
            Self::Send(bytes) => write!(f, "Send({} bytes)", bytes.len()),
            Self::DisableNagling => f.write_str("DisableNagling"),
            Self::ArmHeartbeat => f.write_str("ArmHeartbeat"),
            Self::Disconnect => f.write_str("Disconnect"),
            // The address and the two tokens are the handoff's credentials.
            Self::ConnectGame(server) => write!(f, "ConnectGame(map {})", server.map_id),
        }
    }
}

/// Everything that stops the session.
///
/// **No variant carries a character name, a token or an identifier**, which is
/// the diagnostics rule for this route rather than a convention: an error
/// string is the one place a redacted newtype cannot protect a value, because
/// the value has already been formatted.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SessionError {
    /// An event or a call arrived in a state that has no transition for it.
    #[error("the session is not in a state that admits {what}")]
    OutOfOrder {
        /// What was attempted. A fixed string, never a value.
        what: &'static str,
    },

    /// The key exchange failed. Only reachable from a malformed key blob.
    #[error(transparent)]
    Crypto(#[from] CryptoError),

    /// A `CtoA` message could not be encoded — a name or an array over its
    /// descriptor's bound.
    #[error(transparent)]
    Encode(#[from] CtoAError),

    /// An `AtoC` message was malformed.
    ///
    /// **Never [`AtoCError::Cursor`]**, which this module reads as "need more
    /// bytes" and never surfaces. Everything else is a protocol violation and
    /// tears the link down, which is the client's own outcome.
    #[error(transparent)]
    Decode(AtoCError),

    /// A character summary did not decode.
    #[error(transparent)]
    Summary(#[from] CharacterSummaryError),

    /// The server's cleartext frame is none the client takes.
    ///
    /// **Never [`HandshakeError::Truncated`]**, which is "need more bytes".
    #[error(transparent)]
    Handshake(HandshakeError),

    /// The server refused the connection before there was a key, and said why.
    ///
    /// The client drops the number and shows a lost connection. Eden shows the
    /// same (`FlowFailure::AuthProtocol`); the log has the number.
    #[error("the account server refused the connection with reason {reason}")]
    ConnectRefused {
        /// The refusal's `u32`. What the server sends here is not known.
        reason: u32,
    },

    /// [`MAX_MESSAGE_BYTES`] of plaintext yielded no complete message.
    #[error("{buffered} buffered bytes yielded no complete message; the stream is desynchronised")]
    Desynchronised {
        /// How much was buffered when the bound was crossed.
        buffered: usize,
    },

    /// `AtoC 3` closed the login transaction with a non-zero net error.
    ///
    /// The integer is carried raw. Naming it is a diagnostics-layer lookup, not
    /// this module's business.
    #[error("the account login was refused with net error {error}")]
    LoginRefused {
        /// The net error value. `0` is `NET_SUCCESS` and the sentinel is
        /// `-1`, not `0`.
        error: u32,
    },

    /// `AtoC 27 BlockInfoError` closed the login transaction: the account is
    /// blocked. The ban text is made from the message's second `u32` (`value`)
    /// and the GM block reason.
    #[error("the account login was refused with net error {error} (blocked)")]
    LoginBlocked {
        /// The net error value.
        error: u32,
        /// The block's `u32` (`n = max(1, (value + 59) / 60)` in the text).
        value: u32,
        /// The GM block reason.
        reason: u32,
    },

    /// `AtoC 3` closed the character-select transaction with a non-zero
    /// net error. See [`Self::LoginRefused`].
    #[error("the character selection was refused with net error {error}")]
    SelectRefused {
        /// The net error value.
        error: u32,
    },

    /// `AtoC 3` closed a Play's or a creation's request with a non-zero net
    /// error (and no second request followed, `Session::ask_again`).
    #[error("the instance request was refused with net error {error}")]
    InstanceRefused {
        /// The net error value.
        error: u32,
        /// What the refused request asked for.
        ask: play::InstanceAsk,
    },

    /// The login transaction completed without an `AtoC 17 AccountInfo`.
    ///
    /// The account-level fields would otherwise have to be fabricated, and
    /// `PregameCharacters` has exactly one constructor precisely so that they
    /// cannot be.
    #[error("the login transaction completed with no account info")]
    AccountInfoMissing,

    /// The created character's name is not valid UTF-16, so `CtoA 10` cannot
    /// carry it through this crate's `&str` encoder.
    #[error("the created character's name is not valid UTF-16")]
    CreatedName,

    /// An account prefs upload past the client's `0x800` bytes
    /// ([`account_prefs`]).
    #[error("the account prefs blob is {len} bytes, past 0x800")]
    PrefsTooLong {
        /// Its length.
        len: usize,
    },

    /// [`Session::select_character`] was given an index past the list.
    #[error("character index {index} is past the {count} characters received")]
    NoSuchCharacter {
        /// The index asked for. Never a name.
        index: usize,
        /// How many characters the login transaction delivered.
        count: usize,
    },

    /// A Play or redirect into a map past the game program's zone table: no
    /// game type exists for it, so no `CtoA 41` is sent. Only a program older
    /// than the server's maps can meet one.
    #[error("map {map_id} is past the game program's zone table; nothing was sent")]
    MapPastZoneTable {
        /// The map asked for.
        map_id: u32,
    },
}

/// How a [`Session::delete_character`] transaction ended, taken once with
/// [`Session::take_delete_outcome`].
///
/// What the client shows: `0` removes the character by name; `1` does nothing
/// more; any other value shows the net error. What `1` means is not known.
/// **Carries an index, never a name.**
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeleteOutcome {
    /// `NET_SUCCESS`: the character left [`Session::pregame`]; the ones after
    /// it moved down one.
    Deleted {
        /// Its index in [`PregameCharacters::characters`] before the removal.
        index: usize,
    },
    /// Any other net error: the list is unchanged.
    Refused {
        /// The net error value, raw (see [`SessionError::LoginRefused`]).
        error: u32,
    },
}

/// How a rename (`CtoA 42` / `55`) ended, on its
/// `AtoC 3`. **An index, never a name.**
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RenameOutcome {
    /// `NET_SUCCESS`: the card at `index` carries the new name, its error
    /// cleared ([`PregameCharacters::rename`]).
    Renamed {
        /// The card's index.
        index: usize,
    },
    /// Any other net error: nothing changed (the client shows the net error).
    Refused {
        /// The net error.
        error: u32,
    },
}

/// A rename whose `AtoC 3` has not arrived: its transaction, card and name.
#[derive(Debug)]
struct PendingRename {
    trans: u32,
    index: usize,
    name: String,
    /// `CtoA 55`: success counts one paid rename used.
    paid: bool,
}

/// A `CtoA 7` whose `AtoC 3` has not arrived.
///
/// The record is identified **by name**; an index is equivalent here, because
/// nothing can change the list while
/// [`SessionState::CharacterDeleteSent`] holds: records arrive only on the login
/// transaction.
#[derive(Clone, Copy, Debug)]
struct PendingDelete {
    trans: u32,
    index: usize,
}

// --- The machine ------------------------------------------------------------

/// The account-level fields of the **login** `AtoC 17`.
///
/// Held separately from [`PregameCharacters`] until edge 15 because the
/// character records may arrive **first** — the account info arrives after the
/// characters. Buffering both and assembling at completion makes this module
/// correct under either order.
#[derive(Debug)]
struct AccountFields {
    territory: u32,
    billing: u32,
    /// The content major and minor bits (from the account info), for the
    /// chapter masks (`crate::ChapterMasks`).
    content_bits: [u64; 2],
    /// The accepted EULA version (`crate::eula`, assumed).
    eula: u8,
    /// The paid renames used.
    renames_used: u32,
    features: Vec<u32>,
    account_guid: Guid,
    character_guid: Guid,
}

/// One decoded inbound message, reduced to what this machine acts on.
///
/// Owned rather than borrowed so the plaintext buffer's borrow ends before the
/// machine mutates itself — and, more importantly, so the 62-byte summary blob
/// with its padding is decoded once, on arrival, and never reaches anything
/// downstream.
#[derive(Debug)]
enum Inbound {
    Character {
        trans: u32,
        card: CharacterCard,
        /// The clear name, for `CtoA 10`. See the module docs.
        name: String,
        guid: Guid,
        place: play::Place,
        /// The summary to write again from ([`own_summary`]).
        record: Option<SummaryRecord>,
    },
    Account {
        trans: u32,
        fields: AccountFields,
    },
    Complete {
        trans: u32,
        error: u32,
    },
    /// `AtoC 27`: a block that completes its transaction.
    Blocked {
        trans: u32,
        value: u32,
        reason: u32,
        error: u32,
    },
    /// `AtoC 9`, the game server for a `CtoA 41`.
    Redirect(RedirectClientResponse),
    /// Any other opcode the login route carries. Dropped and counted; see
    /// the module docs' property 1 (`AtoC 22` is kept:
    /// [`Inbound::AccountPrefs`]).
    Other,
    /// `AtoC 1 RegisterResponse`: the login's gate (`retail.rs`).
    Register,
    /// `AtoC 22 AccountAuthData`: the account's preference blob.
    AccountPrefs(AccountPrefsBlob),
    /// `AtoC 10`/`11`/`32`: the friend feed (`crate::friends`).
    Friend(crate::friends::FriendEvent),
    /// `AtoC 26`: a `CtoA 11`'s counts, by language.
    InstanceCounts {
        trans: u32,
        counts: [u32; crate::maps::world_map::district::LANGUAGES],
    },
    /// `AtoC 4 StringResponse`: a transaction's string, for a friend
    /// transaction ([`friends`]). Its `Debug` prints the length.
    String {
        trans: u32,
        text: friends::Units,
    },
    /// `AtoC 12 PlayerWhisper`: a whisper from a player elsewhere
    /// (`crate::friends::whisper`).
    Whisper(crate::friends::whisper::IncomingWhisper),
    /// `AtoC 13 SendText`: a system text (`crate::chat::system_text`).
    SystemText(crate::chat::system_text::SystemText),
    /// `AtoC 21 AccessKeyType`: the key check's answer ([`access_key`]).
    AccessKeyType(eden_account::msg::atoc::AccessKeyType),
    /// `AtoC 6 AccountAddCdKeyResult`: an added key ([`access_key`]); its
    /// other values are not read.
    KeyAdded {
        trans: u32,
    },
    /// `AtoC 38 ShopPromotionBits`: a `CtoA 53`'s answer.
    PromotionBits {
        trans: u32,
        bits: u32,
    },
    /// `AtoC 23 MotdTextResponse`: one chunk (empty: the end).
    MotdChunk(Vec<u8>),
    /// `AtoC 20 AccountEMailStatus`: the account's e-mail status.
    EmailStatus {
        trans: u32,
        status: u32,
    },
}

/// `AtoC 22`'s payload, the account's preference blob (≤ 2048 bytes by the decoder's bound). The
/// base of an upload ([`account_prefs`]). Its `Debug` prints the length: the blob carries the
/// account's `SlotOrder` string and login-method values.
struct AccountPrefsBlob(Vec<u8>);

impl fmt::Debug for AccountPrefsBlob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccountPrefsBlob({} bytes)", self.0.len())
    }
}

/// The session machine.
///
/// Construct with [`Session::new`], feed [`SessionEvent`]s, move the returned
/// [`Directive`]s. It is `Send` and holds no handle to anything.
pub struct Session {
    state: SessionState,
    config: LinkConfig,
    /// Held from edge 6 until edge 12 consumes it.
    signed_in: Option<SignedIn>,
    exchange: Option<KeyExchange>,
    ciphers: Option<SessionCiphers>,
    /// The cleartext accumulator, used only while [`SessionState::LinkKeying`].
    handshake: Vec<u8>,
    /// The decrypted accumulator. Bounded by [`MAX_MESSAGE_BYTES`].
    plain: Vec<u8>,
    next_trans: u32,
    login_trans: u32,
    select_trans: u32,
    /// The `CtoA 41` that asked for the creation instance.
    creation_trans: u32,
    account: Option<AccountFields>,
    cards: Vec<CharacterCard>,
    /// Character names in the clear, parallel to `cards`. **Never logged, and
    /// unreachable from outside this module** — see the module docs.
    names: Vec<String>,
    /// `AtoC 7` character GUIDs, parallel to `names`; `None` for a character
    /// created this session. For the game connect ([`play`]).
    guids: Vec<Option<Guid>>,
    /// Where each character's Play goes, parallel to `names` ([`play`]).
    places: Vec<play::Place>,
    /// Each character's summary as the server has it, and the write of one
    /// ([`own_summary`]).
    summaries: own_summary::Summaries,
    account_guid: Option<Guid>,
    play: Option<play::PendingPlay>,
    /// The driver's latest OS millisecond time ([`Self::set_os_time`]).
    os_time_ms: u32,
    /// This connection's first `AtoC 1` arrived (`retail.rs`).
    registered: bool,
    /// The account's current character, per the latest `AtoC 17`.
    current_character: Option<Guid>,
    /// The latest `CtoA 53`, until its `AtoC 3`.
    promo_trans: Option<u32>,
    /// The latest `AtoC 38 ShopPromotionBits` value on [`Self::promo_trans`],
    /// until [`Self::take_promotion_bits`].
    promotion_bits: Option<u32>,
    /// The login's accepted EULA version, then the one
    /// [`Self::accept_eula`] sent.
    accepted_eula: Option<u8>,
    /// The login's `AtoC 20` status.
    email_status: Option<u32>,
    /// A resend (`CtoA 23`) on the wire.
    resend_trans: Option<u32>,
    /// Its `AtoC 3` error, until [`Self::take_resend_reply`].
    resend_reply: Option<u32>,
    /// `AtoC 23`'s chunks so far ([`motd::MotdStream`]).
    motd_stream: motd::MotdStream,
    /// A finished `AtoC 23` stream's file, until
    /// [`Self::take_motd`].
    motd: Option<motd::MotdFile>,
    pregame: Option<PregameCharacters>,
    pending_delete: Option<PendingDelete>,
    delete_outcome: Option<DeleteOutcome>,
    /// A rename on the wire ([`Self::rename_character`]).
    pending_rename: Option<PendingRename>,
    /// The last rename's end, until [`Self::take_rename_outcome`].
    rename_outcome: Option<RenameOutcome>,
    dropped: u64,
    /// The newest message's opcode, in and out ([`Self::last_opcodes`]).
    last_in: Option<u16>,
    last_out: Cell<Option<u16>>,
    /// `AtoC 22`'s preference blob, the newest ([`Self::account_prefs`]).
    account_prefs: Option<Vec<u8>>,
    /// Preferences 4/3 as the screens hold them now
    /// ([`Self::set_district_prefs`]), read by a Play in place of
    /// `account_prefs`' copy: the client reads prefs 4 and 3 at Play.
    district_prefs: Option<(u32, u32)>,
    /// The newest of `AtoC 22` and the last upload ([`account_prefs`]).
    prefs_last: Option<Vec<u8>>,
    /// The last upload's transaction, until its `AtoC 3`.
    prefs_trans: Option<u32>,
    /// That `AtoC 3`'s net error, until taken.
    prefs_reply: Option<u32>,
    /// The live journal ([`Self::with_journal`]).
    journal: Option<JournalSink>,
    /// The refused in-game redirect until taken
    /// ([`Self::take_redirect_refusal`]).
    redirect_refusal: Option<(u32, play::InstanceAsk)>,
    /// The friend feed until taken ([`Self::take_friend_events`]).
    friend_events: Vec<FriendEvent>,
    /// `CtoA 11` transactions awaiting their `AtoC 26`
    /// ([`Self::query_instance_count`]).
    count_queries: Vec<CountQueryTrans>,
    /// Answered counts until taken ([`Self::take_district_counts`]).
    count_reports: Vec<crate::maps::world_map::district::counts::CountReport>,
    /// Friend transactions awaiting their `AtoC 3` ([`Self::send_friend`]).
    friend_trans: Vec<friends::FriendTrans>,
    /// `AtoC 12` whispers until taken ([`Self::take_whispers`]).
    whispers: Vec<crate::friends::whisper::IncomingWhisper>,
    /// `AtoC 13` system texts until taken ([`Self::take_system_texts`]).
    system_texts: Vec<crate::chat::system_text::SystemText>,
    /// The zone kinds a Play's `CtoA 41` game type is read from
    /// ([`Self::with_zone_kinds`]).
    zone_kinds: Option<crate::instance::ZoneKinds>,
    /// The current territory once a Play or a redirect set it
    /// (`play::current_territory`); the home territory before.
    current_territory: Option<i32>,
    /// The key check in flight ([`access_key`]).
    access_key: access_key::AccessKeyCheck,
}

/// One `CtoA 11` in flight: its transaction and what it asked.
#[derive(Clone, Copy, Debug)]
struct CountQueryTrans {
    trans: u32,
    mission: u32,
    territory: i32,
}

/// The friend events kept between two takes: a full friends list (100) and
/// ignore list (20), each record's status and location, with room.
const MAX_FRIEND_EVENTS: usize = 1024;
/// Whispers kept between two takes (Eden's bound; one take per feed).
const MAX_WHISPERS: usize = 64;
/// Count queries in flight, and answers kept between two takes (Eden's
/// bound; one per list open).
const MAX_COUNT_QUERIES: usize = 16;

impl fmt::Debug for Session {
    /// Hand-written, and one of the fields is why: `names` holds character
    /// names in the clear. A derived `Debug` would print them into whatever
    /// formatted a `Session`, which is exactly the leak `CharacterName`
    /// exists to prevent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("state", &self.state)
            // `names.len`, not `cards.len`: the cards move into the view
            // model at edge 15 and this stays the count for the whole
            // session. A count is what the diagnostics rules permit here; the
            // names themselves are what it forbids.
            .field("characters", &self.names.len())
            .field("dropped", &self.dropped)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// A session waiting for Leg A.
    ///
    /// The machine starts at [`SessionState::PortalSignIn`] because the portal
    /// is already the caller's to drive; nothing here starts it.
    #[must_use]
    pub fn new(config: LinkConfig) -> Self {
        Self {
            state: SessionState::PortalSignIn,
            config,
            signed_in: None,
            exchange: None,
            ciphers: None,
            handshake: Vec::new(),
            plain: Vec::new(),
            // Transaction ids start at 1; zero is not assumed usable.
            next_trans: 1,
            login_trans: 0,
            select_trans: 0,
            creation_trans: 0,
            account: None,
            cards: Vec::new(),
            names: Vec::new(),
            guids: Vec::new(),
            places: Vec::new(),
            summaries: own_summary::Summaries::default(),
            account_guid: None,
            play: None,
            os_time_ms: 0,
            registered: false,
            current_character: None,
            promo_trans: None,
            promotion_bits: None,
            accepted_eula: None,
            resend_trans: None,
            resend_reply: None,
            email_status: None,
            motd_stream: motd::MotdStream::default(),
            motd: None,
            pregame: None,
            pending_delete: None,
            delete_outcome: None,
            pending_rename: None,
            rename_outcome: None,
            dropped: 0,
            last_in: None,
            last_out: Cell::new(None),
            account_prefs: None,
            district_prefs: None,
            prefs_last: None,
            prefs_trans: None,
            prefs_reply: None,
            journal: None,
            redirect_refusal: None,
            friend_events: Vec::new(),
            count_queries: Vec::new(),
            count_reports: Vec::new(),
            friend_trans: Vec::new(),
            whispers: Vec::new(),
            system_texts: Vec::new(),
            zone_kinds: None,
            current_territory: None,
            access_key: access_key::AccessKeyCheck::default(),
        }
    }

    /// Hands every `AtoC` decoded and every `CtoA` encrypted to `sink`, as
    /// metadata only (`eden_core::journal`).
    #[must_use]
    pub fn with_journal(mut self, sink: Option<JournalSink>) -> Self {
        self.journal = sink;
        self
    }

    /// The zone kinds (from the game executable) a Play's `CtoA 41` takes its
    /// game type from (`play`'s `request_instance`).
    #[must_use]
    pub fn with_zone_kinds(mut self, kinds: Option<crate::instance::ZoneKinds>) -> Self {
        self.zone_kinds = kinds;
        self
    }

    /// Where the machine is.
    #[must_use]
    pub const fn state(&self) -> SessionState {
        self.state
    }

    /// The pregame view model, once edge 15 has fired.
    ///
    /// `None` before [`SessionState::Pregame`] is first reached. Once it
    /// exists it is never rebuilt: `AtoC 17`'s re-select instance is
    /// **reduced** — both ownership words zero and an empty access feature
    /// array — so a panel repopulated from the newest one shows the user
    /// losing every entitlement at the moment they change character.
    #[must_use]
    pub const fn pregame(&self) -> Option<&PregameCharacters> {
        self.pregame.as_ref()
    }

    /// The newest `AtoC 38 ShopPromotionBits` value since the last call, for
    /// character select, which shows the `Purchase` button when bit 0 is set.
    pub const fn take_promotion_bits(&mut self) -> Option<u32> {
        self.promotion_bits.take()
    }

    /// Whether the login's account e-mail status asks for validation:
    /// `(status & !1) == 2`, i.e. 2 or 3 (validation rejected / returned). The
    /// client then shows a validation dialog before the EULA check (the dialog
    /// is not built).
    #[must_use]
    pub fn email_validation_due(&self) -> bool {
        self.email_status.is_some_and(|s| s & !1 == 2)
    }

    /// The EULA the logged-in account must accept before going on
    /// (`crate::eula::due` over the login's home territory and accepted
    /// version); `None` to go on.
    #[must_use]
    pub fn eula_due(&self) -> Option<crate::eula::Eula> {
        let home = self.pregame.as_ref()?.territory();
        crate::eula::due(home, self.accepted_eula?)
    }

    /// The EULA dialog's Accept,
    /// `CtoA 38 {u8}`.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off the pregame.
    pub fn accept_eula(&mut self, version: u8) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.state == SessionState::Pregame, "a EULA accept")?;
        let flush = self.flush(&[CtoA::AccountSetEulaVersion { version }])?;
        self.accepted_eula = Some(version);
        Ok(vec![flush])
    }

    /// The account's email resend
    /// (`CtoA 23 {trans}`), the validation dialog's resend; its
    /// `AtoC 3` comes back through [`Self::take_resend_reply`].
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off the pregame or with one pending.
    pub fn resend_email(&mut self) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::Pregame && self.resend_trans.is_none(),
            "an e-mail resend",
        )?;
        let trans = self.next_trans;
        let bytes = self.encoded(&CtoA::AccountResendEmail { trans })?;
        self.next_trans = Self::after(self.next_trans);
        self.resend_trans = Some(trans);
        Ok(vec![self.encrypted(bytes)])
    }

    /// The resend's net error (`NET_SUCCESS` is 0), once its `AtoC 3`
    /// arrived.
    pub const fn take_resend_reply(&mut self) -> Option<u32> {
        self.resend_reply.take()
    }

    fn on_resend_complete(&mut self, trans: u32, error: u32) -> bool {
        if self.resend_trans.take_if(|t| *t == trans).is_some() {
            self.resend_reply = Some(error);
            true
        } else {
            false
        }
    }

    /// The server's new MOTD file (`AtoC 23`), once its stream ended, since the
    /// last call.
    pub fn take_motd(&mut self) -> Option<motd::MotdFile> {
        self.motd.take()
    }

    /// The account's preference blob (`AtoC 22`),
    /// once one arrived: `crate::prefs` walks it. Never logged; an upload
    /// builds on it ([`account_prefs`]).
    #[must_use]
    pub fn account_prefs(&self) -> Option<&[u8]> {
        self.account_prefs.as_deref()
    }

    /// The account's `Guid` (`AtoC 7`), once the login completed. Never
    /// logged; Eden keys per-account local files by a digest of it.
    #[must_use]
    pub const fn account_guid(&self) -> Option<Guid> {
        self.account_guid
    }

    /// How many decoded messages had no handler.
    ///
    /// Not an error count: this counter replaces a log line per occurrence.
    #[must_use]
    pub const fn dropped_messages(&self) -> u64 {
        self.dropped
    }

    /// Advances the machine.
    ///
    /// # Errors
    ///
    /// [`SessionError`]. Every variant is terminal for the link — there is no
    /// recoverable protocol error on this connection, as in the client, which
    /// drops the connection on a malformed field rather than resynchronising.
    pub fn handle(&mut self, event: SessionEvent<'_>) -> Result<Vec<Directive>, SessionError> {
        match event {
            SessionEvent::PortalBlocked(blocked) => self.on_portal_blocked(blocked),
            SessionEvent::PortalSignedIn(signed_in) => self.on_portal_signed_in(signed_in),
            SessionEvent::Connected => self.on_connected(),
            SessionEvent::Received(bytes) => self.on_received(bytes),
            SessionEvent::PingDue { timestamp } => self.on_ping_due(timestamp),
            SessionEvent::Disconnected => {
                self.state = SessionState::Stopped;
                Ok(Vec::new())
            }
        }
    }

    /// Selects a character by its index in
    /// [`PregameCharacters::characters`] — edge 16, `CtoA 10`.
    ///
    /// **By index and not by name**, and that is the module docs' one
    /// concession rather than an ergonomic choice: the protocol identifies a
    /// character by name and [`CharacterName`] has no accessor, so the name is
    /// read from this module's private copy and never crosses the boundary.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside [`SessionState::Pregame`], or
    /// [`SessionError::NoSuchCharacter`] for an index past the list.
    pub fn select_character(&mut self, index: usize) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.state == SessionState::Pregame, "a character selection")?;
        let count = self.names.len();
        let name = self
            .names
            .get(index)
            .ok_or(SessionError::NoSuchCharacter { index, count })?;

        let trans = self.next_trans;
        self.next_trans = Self::after(self.next_trans);
        self.select_trans = trans;

        let bytes = self.encoded(&CtoA::CharacterSelect(CharacterSelect { trans, name }))?;
        let directive = self.encrypted(bytes);
        self.play = None;
        self.state = SessionState::CharacterSelectSent;
        Ok(vec![directive])
    }

    /// Deletes a character by its index in [`PregameCharacters::characters`]
    /// — `CtoA 7`, answered by one `AtoC 3`.
    ///
    /// By index for the reason [`Self::select_character`] gives. The typed-name
    /// confirmation is the screen's and happens before this call. Nothing
    /// changes until the reply: [`Self::take_delete_outcome`] reports it, and
    /// only `NET_SUCCESS` removes the card. The server re-sends no character
    /// list after a delete.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside [`SessionState::Pregame`], or
    /// [`SessionError::NoSuchCharacter`] for an index past the list.
    pub fn delete_character(&mut self, index: usize) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.state == SessionState::Pregame, "a character delete")?;
        let count = self.names.len();
        let name = self
            .names
            .get(index)
            .ok_or(SessionError::NoSuchCharacter { index, count })?;

        let trans = self.next_trans;
        let bytes = self.encoded(&CtoA::CharacterDelete(CharacterDelete { trans, name }))?;
        self.next_trans = Self::after(self.next_trans);
        self.pending_delete = Some(PendingDelete { trans, index });
        let directive = self.encrypted(bytes);
        self.state = SessionState::CharacterDeleteSent;
        Ok(vec![directive])
    }

    /// A character rename (`CtoA 42`, the forced rename)
    /// or, `paid`, the paid rename (`CtoA 55`), for the card at `index`.
    /// Nothing changes until its `AtoC 3` ([`Self::take_rename_outcome`]). The
    /// name is the player's typing; never logged.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off the pregame or with a rename pending,
    /// [`SessionError::NoSuchCharacter`] past the list, or the encoder's (a
    /// name of 20 units or more).
    pub fn rename_character(
        &mut self,
        index: usize,
        name: &str,
        paid: bool,
    ) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::Pregame && self.pending_rename.is_none(),
            "a character rename",
        )?;
        let count = self.names.len();
        let old_name = self
            .names
            .get(index)
            .ok_or(SessionError::NoSuchCharacter { index, count })?;
        let trans = self.next_trans;
        let m = CharacterRename {
            trans,
            old_name,
            new_name: name,
        };
        let msg = if paid {
            CtoA::CharacterPaidRename(m)
        } else {
            CtoA::CharacterRename(m)
        };
        let bytes = self.encoded(&msg)?;
        self.next_trans = Self::after(self.next_trans);
        self.pending_rename = Some(PendingRename {
            trans,
            index,
            name: name.to_owned(),
            paid,
        });
        Ok(vec![self.encrypted(bytes)])
    }

    /// The last rename's end, once its `AtoC 3` has arrived.
    pub const fn take_rename_outcome(&mut self) -> Option<RenameOutcome> {
        self.rename_outcome.take()
    }

    /// The pending rename's `AtoC 3`: success renames the card in both lists
    /// (`CtoA 10` names the character by its new name from now on).
    fn on_rename_complete(&mut self, trans: u32, error: u32) -> bool {
        if self
            .pending_rename
            .as_ref()
            .is_none_or(|p| p.trans != trans)
        {
            return false;
        }
        let Some(p) = self.pending_rename.take() else {
            return false;
        };
        self.rename_outcome = Some(if error == NET_SUCCESS {
            if let Some(view) = self.pregame.as_mut() {
                view.rename(p.index, CharacterName::new(p.name.clone()));
                if p.paid {
                    view.use_paid_rename();
                }
            }
            if let Some(slot) = self.names.get_mut(p.index) {
                *slot = p.name;
            }
            RenameOutcome::Renamed { index: p.index }
        } else {
            RenameOutcome::Refused { error }
        });
        true
    }

    /// The outcome of the last delete, once its `AtoC 3` has arrived; `None`
    /// before that and after it was taken.
    pub const fn take_delete_outcome(&mut self) -> Option<DeleteOutcome> {
        self.delete_outcome.take()
    }

    /// Tears the link down — edge 19, `CtoA 14 {status 0}` then `CtoA 13`.
    ///
    /// The explicit teardown is part of why this link reads as a persistent
    /// account session rather than a login phase.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] before the link is encrypted — there is
    /// nothing to say and no cipher to say it with.
    pub fn sign_out(&mut self) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "a sign-out")?;
        // Opcode 13 has no known field, and the table's transaction-id
        // convention does not hold there, so zero is sent rather than a
        // transaction id. The pair leaves in one write.
        let flush = self.flush(&[
            CtoA::SetPlayerStatus {
                status: PLAYER_STATUS_OFFLINE,
            },
            CtoA::Disconnect { unnamed_04: 0 },
        ])?;
        self.state = SessionState::LinkClosing;
        Ok(vec![flush, Directive::Disconnect])
    }

    /// `CtoA 17`: a chat line the game server could not deliver (`StoC 262`),
    /// re-sent verbatim over the account link. The text is content: never
    /// logged.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] before the link is encrypted.
    pub fn send_text(&mut self, text: &str) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "an auth chat re-send")?;
        let flush = self.flush(&[CtoA::SendText(SendText { text })])?;
        Ok(vec![flush])
    }

    // --- transitions --------------------------------------------------------

    /// Edges 3 and 5.
    fn on_portal_blocked(&mut self, blocked: Blocked) -> Result<Vec<Directive>, SessionError> {
        match self.state {
            SessionState::PortalSignIn | SessionState::PortalBlocked(_) => {
                self.state = SessionState::PortalBlocked(blocked);
                Ok(Vec::new())
            }
            _ => Err(SessionError::OutOfOrder {
                what: "a portal block",
            }),
        }
    }

    /// Edge 6 into edge 7: the portal's `(userId, gameToken)` pair is in hand,
    /// so the machine asks for a socket.
    fn on_portal_signed_in(&mut self, signed_in: SignedIn) -> Result<Vec<Directive>, SessionError> {
        match self.state {
            SessionState::PortalSignIn | SessionState::PortalBlocked(_) => {
                self.signed_in = Some(signed_in);
                self.state = SessionState::LinkConnecting;
                Ok(vec![Directive::Connect])
            }
            _ => Err(SessionError::OutOfOrder {
                what: "a portal sign-in",
            }),
        }
    }

    /// Edges 8 and 9, which are one step: the client writes both before it
    /// reads anything.
    fn on_connected(&mut self) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.state == SessionState::LinkConnecting, "a connection")?;

        // Edge 8. Retail sends these 16 bytes with the connect; Eden sends them
        // here, on `Connected`, because they are protocol and not transport —
        // the same call `eden-network`'s file session already makes for its own
        // 21-byte blob.
        let header = auth_connect_header(self.config.build_id).to_vec();

        // Edge 9.
        let params = DhParams::from_client_key_blob(&self.config.key_blob)?;
        let exchange = KeyExchange::start(&params, &self.config.exponent);
        let frame = client_public_frame(exchange.client_public().as_le_bytes()).to_vec();

        self.exchange = Some(exchange);
        self.state = SessionState::LinkKeying;
        Ok(vec![Directive::Send(header), Directive::Send(frame)])
    }

    /// Everything inbound. Cleartext while keying, RC4 after.
    fn on_received(&mut self, bytes: &[u8]) -> Result<Vec<Directive>, SessionError> {
        match self.state {
            SessionState::LinkKeying => self.on_keying_bytes(bytes),
            SessionState::LinkEncrypted
            | SessionState::AccountLoginSent
            | SessionState::Pregame
            | SessionState::CharacterSelectSent
            | SessionState::CharacterDeleteSent
            | SessionState::CreationInstanceRequested
            | SessionState::CreationInstance
            | SessionState::PlayInstanceRequested
            | SessionState::PlayInstance
            | SessionState::AccessKeyCheckSent
            | SessionState::AccessKeyChecked
            | SessionState::LinkClosing => {
                self.absorb(bytes);
                self.drain()
            }
            _ => Err(SessionError::OutOfOrder {
                what: "inbound bytes",
            }),
        }
    }

    /// Edge 10, and the transition out of cleartext.
    ///
    /// The frame may arrive in any number of pieces, and bytes past it are
    /// already ciphertext — the server does not wait for the client's next
    /// send. Both are handled here rather than assumed away.
    fn on_keying_bytes(&mut self, bytes: &[u8]) -> Result<Vec<Directive>, SessionError> {
        self.handshake.extend_from_slice(bytes);
        let mut cur = Cursor::new(&self.handshake);
        let mask = match decode_server_raw(&mut cur) {
            Ok(ServerRawFrame::Key { mask, .. }) => mask,
            Ok(ServerRawFrame::Refused { reason }) => {
                return Err(SessionError::ConnectRefused { reason });
            }
            Err(HandshakeError::Truncated) => return Ok(Vec::new()),
            Err(error) => return Err(SessionError::Handshake(error)),
        };
        let frame_len = cur.position();

        let exchange = self.exchange.take().ok_or(SessionError::OutOfOrder {
            what: "a server key frame",
        })?;
        self.ciphers = Some(exchange.accept_server_mask(&mask));
        self.state = SessionState::LinkEncrypted;

        let mut out = self.after_keying()?;

        // Anything past the key frame is the first ciphertext.
        let rest: Vec<u8> = self.handshake.split_off(frame_len);
        self.handshake.clear();
        if !rest.is_empty() {
            self.absorb(&rest);
            out.append(&mut self.drain()?);
        }
        Ok(out)
    }

    /// Edges 11 and 12 — the first sends, then the login.
    ///
    /// `{1, 2[, 22]}` leave in ONE write, then Nagling goes off;
    /// `22` only for a non-English [`LinkConfig::language`]. The
    /// login waits for the first `AtoC 1` ([`Self::on_register`]).
    fn after_keying(&mut self) -> Result<Vec<Directive>, SessionError> {
        let mut messages = vec![
            CtoA::Unnamed1(Unnamed1 {
                user_name: &self.config.user_name,
                computer_name: &self.config.computer_name,
            }),
            CtoA::Unnamed2(Unnamed2 {
                build_id: self.config.build_id,
                machine_id: &self.config.machine_id,
            }),
        ];
        if self.config.language != 0 {
            messages.push(CtoA::SetLanguage {
                language: self.config.language,
            });
        }
        let plain = self.plaintext(&messages)?;
        Ok(vec![self.encrypted(plain), Directive::DisableNagling])
    }

    /// Edge 12's `CtoA 56`, plaintext, for the flush the first `AtoC 1`
    /// draws ([`Self::on_register`]).
    fn login_message(&mut self) -> Result<Vec<u8>, SessionError> {
        let signed_in = self.signed_in.take().ok_or(SessionError::OutOfOrder {
            what: "an account login with no portal result",
        })?;
        let trans = self.next_trans;
        self.next_trans = Self::after(self.next_trans);
        self.login_trans = trans;

        // The one place a portal credential is re-wrapped as an account one.
        //
        // `eden_portal::{UserId, GameToken}` and `eden_account::msg::{UserId,
        // GameToken}` are two declarations of one wire field, so the values
        // cross the redaction boundary here, through the audited
        // `as_bytes_on_wire` read-out, at the one site where they are most
        // sensitive. Deliberately one expression each, with nothing between the
        // read and the re-wrap.
        let user_id = UserId::new(Guid::new(*signed_in.user_id.as_bytes_on_wire()));
        let game_token = GameToken::new(Guid::new(*signed_in.game_token.as_bytes_on_wire()));

        // `-character`, as the client's login sends it; `""` without it. Character
        // select still selects the launch character itself, so a server pick that
        // differs changes nothing here. Assumed: a value the wire cannot carry (20
        // UTF-16 units or more) names no character, so it goes as `""` rather than
        // failing the login.
        let character_name = self
            .config
            .login_character
            .as_ref()
            .map_or("", CharacterName::as_str_for_login_message);
        let character_name = if character_name.encode_utf16().count() < LOGIN_NAME_BOUND {
            character_name
        } else {
            ""
        };
        self.encoded(&CtoA::AccountLoginPortal(AccountLoginPortal {
            trans,
            user_id: &user_id,
            game_token: &game_token,
            character_name,
        }))
    }

    /// The heartbeat. Sent whenever the link is up; the server's reply
    /// is `AtoC 0` and is ignored.
    fn on_ping_due(&mut self, timestamp: u32) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "a heartbeat")?;
        Ok(vec![self.flush(&[CtoA::Ping { timestamp }])?])
    }

    // --- the inbound plaintext stream ---------------------------------------

    /// Decrypts `bytes` and appends them to the plaintext buffer.
    ///
    /// **Exactly once per received byte, in arrival order.** RC4 is a stream
    /// cipher: decrypting the same run twice, or out of order, desynchronises
    /// the keystream irrecoverably.
    fn absorb(&mut self, bytes: &[u8]) {
        let at = self.plain.len();
        self.plain.extend_from_slice(bytes);
        if let Some(ciphers) = self.ciphers.as_mut()
            && let Some(fresh) = self.plain.get_mut(at..)
        {
            ciphers.decrypt_inbound(fresh);
        }
    }

    /// Decodes every complete message in the plaintext buffer.
    ///
    /// Resumption is by **restart**: a message that does not decode is left
    /// where it is and retried when more bytes arrive. That is what keeps
    /// `eden_account::msg` a pure decoder with no suspended state.
    fn drain(&mut self) -> Result<Vec<Directive>, SessionError> {
        let mut out = Vec::new();
        let mut consumed = 0usize;
        loop {
            let step = {
                let Some(buf) = self.plain.get(consumed..) else {
                    break;
                };
                if buf.is_empty() {
                    break;
                }
                let mut cur = Cursor::new(buf);
                match AtoC::decode(&mut cur) {
                    Ok(msg) => {
                        self.last_in = Some(msg.opcode());
                        let inbound = Self::classify(&msg)?;
                        if let Some(sink) = self.journal.as_ref() {
                            sink(JournalEntry {
                                link: JournalLink::Auth,
                                direction: JournalDirection::In,
                                opcode: msg.opcode(),
                                len: cur.position(),
                                handling: if matches!(inbound, Inbound::Other) {
                                    JournalHandling::Typed
                                } else {
                                    JournalHandling::Handled
                                },
                                value: None,
                                // The auth link carries no payload.
                                payload: None,
                            });
                        }
                        Some((cur.position(), inbound))
                    }
                    // "Need more bytes", which `AtoC::decode`'s own docs tell
                    // the caller to read this way. Every other error is a
                    // protocol violation.
                    Err(AtoCError::Cursor(_)) => None,
                    Err(err) => return Err(SessionError::Decode(err)),
                }
            };
            let Some((len, inbound)) = step else {
                break;
            };
            consumed = consumed.saturating_add(len);
            match self.apply(inbound) {
                Ok(mut directives) => out.append(&mut directives),
                Err(error) => {
                    // The applied messages leave the buffer on this path too:
                    // a refused Play keeps the session, and the next read
                    // would apply them again.
                    self.plain.drain(..consumed.min(self.plain.len()));
                    return Err(error);
                }
            }
        }
        self.plain.drain(..consumed.min(self.plain.len()));
        if self.plain.len() > MAX_MESSAGE_BYTES {
            return Err(SessionError::Desynchronised {
                buffered: self.plain.len(),
            });
        }
        Ok(out)
    }

    /// Reduces one decoded message to what the machine acts on, decoding the
    /// summary here so the blob never travels.
    fn classify(msg: &AtoC<'_>) -> Result<Inbound, SessionError> {
        match msg {
            AtoC::CharacterListData(record) => Self::classify_character(record),
            AtoC::AccountInfo(info) => Ok(Self::classify_account(info)),
            AtoC::ErrorResponse(err) => Ok(Inbound::Complete {
                trans: err.trans,
                error: err.error,
            }),
            AtoC::RedirectClientResponse(response) => Ok(Inbound::Redirect(*response)),
            // `{u32 trans, u32 value, GM reason, net error}`.
            AtoC::BlockInfoError(block) => Ok(Inbound::Blocked {
                trans: block.unnamed_04,
                value: block.unnamed_08,
                reason: block.gm_reason,
                error: block.error,
            }),
            AtoC::RegisterResponse(_) => Ok(Inbound::Register),
            AtoC::AccessKeyType(t) => Ok(Inbound::AccessKeyType(*t)),
            AtoC::AccountAddCdKeyResult(r) => Ok(Inbound::KeyAdded { trans: r.trans }),
            AtoC::AccountEMailStatus(m) => Ok(Inbound::EmailStatus {
                trans: m.trans,
                status: m.status,
            }),
            AtoC::AccountAuthData(data) => {
                Ok(Inbound::AccountPrefs(AccountPrefsBlob(data.data.to_vec())))
            }
            // The friend feed (`crate::friends`).
            AtoC::FriendListData(d) => Ok(Inbound::Friend(FriendEvent::Data {
                state: d.player_state,
                guid: *d.guid.as_bytes(),
                friend_name: d.name.clone(),
            })),
            AtoC::FriendNotify(n) => Ok(Inbound::Friend(FriendEvent::Notify {
                status: n.player_status,
                guid: *n.guid.as_bytes(),
                friend_name: n.friend_name.clone(),
                character_name: n.character_name.clone(),
            })),
            AtoC::FriendLocationUpdated(l) => Ok(Inbound::Friend(FriendEvent::Location {
                friend_name: l.name.clone(),
                mission: l.map_id,
            })),
            // A district list's counts: `counts[index] = count` for `index <
            // 11`.
            AtoC::ReportInstanceCount2(r) => {
                let mut counts = [0; crate::maps::world_map::district::LANGUAGES];
                for o in &r.outposts {
                    if let Some(slot) = usize::try_from(o.index)
                        .ok()
                        .and_then(|i| counts.get_mut(i))
                    {
                        *slot = o.count;
                    }
                }
                Ok(Inbound::InstanceCounts {
                    trans: r.trans,
                    counts,
                })
            }
            AtoC::PlayerWhisper(w) => {
                Ok(Inbound::Whisper(crate::friends::whisper::IncomingWhisper {
                    sender: w.name.clone(),
                    text: w.text.clone(),
                }))
            }
            AtoC::SendText(t) => Ok(Inbound::SystemText(crate::chat::system_text::SystemText {
                reason: t.error,
                value: t.unnamed_08,
                str1: t.text_a.clone(),
                str2: t.text_b.clone(),
            })),
            AtoC::StringResponse(r) => Ok(Inbound::String {
                trans: r.trans,
                text: friends::Units(r.text.clone()),
            }),
            AtoC::MotdTextResponse(m) => Ok(Inbound::MotdChunk(m.chunk.to_vec())),
            AtoC::ShopPromotionBits(p) => Ok(Inbound::PromotionBits {
                trans: p.trans,
                bits: p.bits,
            }),
            _ => Ok(Inbound::Other),
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "one classifier signature with its siblings"
    )]
    fn classify_character(record: &CharacterListData<'_>) -> Result<Inbound, SessionError> {
        // A summary the client cannot import does not end
        // the session; the character stays, with no summary
        // (the client's select screen sorts it last). Logged by version only —
        // the blob is an account fingerprint.
        let (summary, place) = match CharacterSummary::parse(record.summary) {
            Ok(summary) => (summary, play::Place::of(&summary)),
            Err(error) => {
                tracing::warn!(%error, "a character summary the client could not import: kept blank");
                (CharacterSummary::blank(), play::Place::Unread)
            }
        };
        Ok(Inbound::Character {
            trans: record.trans,
            card: Self::card_from(&record.name, record.error, &summary),
            name: record.name.clone(),
            guid: record.character_guid,
            place,
            record: SummaryRecord::received(record.summary),
        })
    }

    /// One roster card from a name, a record error and a raw summary. Shared
    /// by `AtoC 7` and by [`creation`]'s created character, so the
    /// record-to-card mapping has one copy.
    fn card(name: &str, error: u32, summary: &[u8]) -> Result<CharacterCard, SessionError> {
        let summary = CharacterSummary::parse(summary)?;
        Ok(Self::card_from(name, error, &summary))
    }

    /// [`Self::card`] over a decoded summary.
    fn card_from(name: &str, error: u32, summary: &CharacterSummary) -> CharacterCard {
        CharacterCard {
            name: CharacterName::new(name.to_owned()),
            // Surfaced, not interpreted. The comparison against
            // `NET_SUCCESS` belongs to whoever renders the card; what this
            // module owes it is the constant rather than a literal `0`.
            error,
            last_outpost: summary.last_outpost,
            campaign: summary.campaign,
            level: summary.level,
            is_pvp: summary.is_pvp,
            helm_shown: summary.helm_shown,
            has_guild: summary.has_guild,
            primary_profession: summary.primary_profession,
            secondary_profession: summary.secondary_profession,
            // The decoded word and the decoded worn ids. The raw blob still
            // stops here: `summary` is a `Copy` value and `record.summary` is dropped with the
            // decode buffer.
            appearance_word: summary.appearance_word,
            worn: summary.worn().to_vec(),
            // The other two fields of the same `pieces[]` slots. Two
            // crates spell this pair identically and neither may name the
            // other's type, so the copy is written out: `eden-account`
            // parses the wire and `eden-assets` owns the palette that
            // decodes it, and this is the one place both are in scope.
            // `worn` and `worn_dyes` are the same prefix, so the two
            // vectors are the same length by construction.
            dye: summary
                .worn_dyes()
                .iter()
                .map(|dye| PieceDye {
                    color: dye.color,
                    material: dye.material,
                })
                .collect(),
            // The summary's three bits, back onto the badge word the Info
            // block's icons follow.
            beta_modes: crate::qol::beta_modes::BetaModes::from_summary(
                summary.dhuums_covenant,
                summary.melandrus_accord,
                summary.reforged,
            ),
        }
    }

    fn classify_account(info: &AccountInfo<'_>) -> Inbound {
        Inbound::Account {
            trans: info.trans,
            fields: AccountFields {
                territory: info.territory,
                billing: info.billing,
                content_bits: [info.unnamed_10, info.unnamed_18],
                eula: info.unnamed_110.to_le_bytes()[0],
                renames_used: info.unnamed_114,
                features: info.access_features().collect(),
                account_guid: info.account_guid,
                character_guid: info.character_guid,
            },
        }
    }

    /// Applies one classified message.
    #[expect(clippy::too_many_lines, reason = "one arm per inbound message")]
    fn apply(&mut self, inbound: Inbound) -> Result<Vec<Directive>, SessionError> {
        match inbound {
            Inbound::Character {
                trans,
                card,
                name,
                guid,
                place,
                record,
            } => {
                // A record with no matching in-flight transaction is discarded:
                // no buffering and no error.
                if self.state == SessionState::AccountLoginSent && trans == self.login_trans {
                    self.cards.push(card);
                    self.names.push(name);
                    self.guids.push(Some(guid));
                    self.places.push(place);
                    self.summaries.records.push(record);
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            Inbound::Account { trans, fields } => {
                // Only the login instance populates. The re-select instance is
                // reduced, and `PregameCharacters` has no setter to put it in
                // even if this were wrong.
                if self.state == SessionState::AccountLoginSent
                    && trans == self.login_trans
                    && self.account.is_none()
                {
                    self.account = Some(fields);
                } else if !self.on_reselect_info(trans, &fields) {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            Inbound::Complete { trans, error } => self.on_transaction_complete(trans, error),
            // The login is blocked only on the pending login transaction; on any
            // other the message ends that transaction like an `ErrorResponse`.
            Inbound::Blocked {
                trans,
                value,
                reason,
                error,
            } => {
                if self.state == SessionState::AccountLoginSent
                    && trans == self.login_trans
                    && error != NET_SUCCESS
                {
                    return Err(SessionError::LoginBlocked {
                        error,
                        value,
                        reason,
                    });
                }
                self.on_transaction_complete(trans, error)
            }
            Inbound::Redirect(response) => Ok(self.on_redirect(response)),
            Inbound::Register => self.on_register(),
            // Kept only on the pending login transaction.
            Inbound::EmailStatus { trans, status } => {
                if self.state == SessionState::AccountLoginSent && trans == self.login_trans {
                    self.email_status = Some(status);
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            Inbound::AccessKeyType(t) => {
                if !self.on_access_key_type(&t) {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            Inbound::KeyAdded { trans } => {
                if !self.on_key_added(trans) {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            // Kept for the login's end; the newest wins.
            Inbound::AccountPrefs(blob) => {
                // The upload's dedup buffer too.
                self.prefs_last = Some(blob.0.clone());
                self.account_prefs = Some(blob.0);
                Ok(Vec::new())
            }
            Inbound::Other => {
                self.dropped = self.dropped.saturating_add(1);
                Ok(Vec::new())
            }
            // The client keeps a good file and drops a bad stream silently.
            Inbound::MotdChunk(chunk) => {
                match self.motd_stream.push(&chunk) {
                    Some(Ok(file)) => self.motd = Some(file),
                    // Shorter than the header: the client acts only on 8 bytes or more.
                    // Assumed: the server's answer when the login's CRC matches its copy.
                    Some(Err(motd::MotdError::Short)) => {
                        tracing::debug!("account link: the MOTD is unchanged");
                    }
                    Some(Err(error)) => {
                        tracing::warn!(%error, "account link: the server's MOTD was refused");
                        self.dropped = self.dropped.saturating_add(1);
                    }
                    None => {}
                }
                Ok(Vec::new())
            }
            // Only the pending `CtoA 53`'s answer; its `AtoC 3` still ends it.
            Inbound::PromotionBits { trans, bits } => {
                if self.promo_trans == Some(trans) {
                    self.promotion_bits = Some(bits);
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            // Queued for the friends window (the client queues them too).
            Inbound::Friend(event) => {
                self.push_friend_event(event);
                Ok(Vec::new())
            }
            // The transaction finishes with the report, which carries the
            // counts to `DistrictCounts`.
            Inbound::InstanceCounts { trans, counts } => {
                match self.count_queries.iter().position(|q| q.trans == trans) {
                    Some(i) => {
                        let q = self.count_queries.remove(i);
                        if self.count_reports.len() >= MAX_COUNT_QUERIES {
                            self.count_reports.remove(0);
                        }
                        self.count_reports.push(
                            crate::maps::world_map::district::counts::CountReport {
                                mission: q.mission,
                                territory: q.territory,
                                counts,
                            },
                        );
                    }
                    None => self.dropped = self.dropped.saturating_add(1),
                }
                Ok(Vec::new())
            }
            // Queued for the chat.
            Inbound::Whisper(w) => {
                if self.whispers.len() < MAX_WHISPERS {
                    self.whispers.push(w);
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            // For the chat.
            Inbound::SystemText(t) => {
                if self.system_texts.len() < MAX_WHISPERS {
                    self.system_texts.push(t);
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
            // A friend transaction's string; any other is dropped.
            Inbound::String { trans, text } => {
                if !self.on_friend_string(trans, &text.0) {
                    self.dropped = self.dropped.saturating_add(1);
                }
                Ok(Vec::new())
            }
        }
    }

    /// The friend feed since the last call (`crate::friends`).
    pub fn take_friend_events(&mut self) -> Vec<FriendEvent> {
        std::mem::take(&mut self.friend_events)
    }

    /// One friend event queued, or dropped and counted past the bound.
    fn push_friend_event(&mut self, event: FriendEvent) {
        if self.friend_events.len() < MAX_FRIEND_EVENTS {
            self.friend_events.push(event);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// The `AtoC 12` whispers since the last call.
    pub fn take_whispers(&mut self) -> Vec<crate::friends::whisper::IncomingWhisper> {
        std::mem::take(&mut self.whispers)
    }

    /// The `AtoC 13` system texts since the last call.
    pub fn take_system_texts(&mut self) -> Vec<crate::chat::system_text::SystemText> {
        std::mem::take(&mut self.system_texts)
    }

    /// The district counts answered since the last call.
    pub fn take_district_counts(
        &mut self,
    ) -> Vec<crate::maps::world_map::district::counts::CountReport> {
        std::mem::take(&mut self.count_reports)
    }

    /// Sends `CtoA 11 QueryInstanceCount {trans, gameType, territory, mission}`
    /// (a transaction; the district list's open,
    /// `world_map::district::counts`). The `AtoC 26` comes back through
    /// [`Self::take_district_counts`].
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] before the link is encrypted.
    pub fn query_instance_count(
        &mut self,
        mission: u32,
        territory: i32,
        game_type: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "an instance count query")?;
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::QueryInstanceCount {
            trans,
            game_type,
            territory: territory.cast_unsigned(),
            mission,
        }])?;
        self.next_trans = Self::after(self.next_trans);
        if self.count_queries.len() >= MAX_COUNT_QUERIES {
            self.count_queries.remove(0);
        }
        self.count_queries.push(CountQueryTrans {
            trans,
            mission,
            territory,
        });
        Ok(vec![flush])
    }

    /// Sends `CtoA 14 {u32 player status}`, sent directly, no transaction. The
    /// friends window's status selector.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] before the link is encrypted.
    pub fn set_player_status(&mut self, status: u32) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "a player status")?;
        let flush = self.flush(&[CtoA::SetPlayerStatus { status }])?;
        Ok(vec![flush])
    }

    /// The text language changed to `language`: on a keyed link `CtoA 22
    /// {u32 language}` goes alone, English (`0`) too; before that the login's
    /// first write carries it ([`Self::after_keying`]). The language already
    /// told sends nothing.
    ///
    /// # Errors
    ///
    /// [`SessionError`] when the message cannot be written.
    pub fn set_language(&mut self, language: u32) -> Result<Vec<Directive>, SessionError> {
        if std::mem::replace(&mut self.config.language, language) == language
            || self.ciphers.is_none()
        {
            return Ok(Vec::new());
        }
        Ok(vec![self.flush(&[CtoA::SetLanguage { language }])?])
    }

    /// Edges 15 and 17 — `AtoC 3` on a transaction this machine started.
    ///
    /// An `ErrorResponse` completes the pending transaction with its `trans`,
    /// the *select* transaction among them.
    /// Assumed: it ends the *login* transaction (`CtoA 56`) the same way.
    fn on_transaction_complete(
        &mut self,
        trans: u32,
        error: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        if self.state == SessionState::AccountLoginSent && trans == self.login_trans {
            if error != NET_SUCCESS {
                return Err(SessionError::LoginRefused { error });
            }
            let fields = self
                .account
                .take()
                .ok_or(SessionError::AccountInfoMissing)?;
            self.account_guid = Some(fields.account_guid);
            self.current_character = Some(fields.character_guid);
            self.accepted_eula = Some(fields.eula);
            let [major, minor] = fields.content_bits;
            let mut view =
                PregameCharacters::from_login(fields.territory, fields.billing, fields.features)
                    .with_content_bits(major, minor)
                    .with_paid_renames_used(fields.renames_used);
            for card in self.cards.drain(..) {
                view.push(card);
            }
            self.pregame = Some(view);
            self.state = SessionState::Pregame;
            return self.after_login();
        }
        if self.state == SessionState::CharacterSelectSent && trans == self.select_trans {
            if error != NET_SUCCESS {
                return Err(SessionError::SelectRefused { error });
            }
            return self.after_select();
        }
        if let Some(asked) = self.ask_again(trans, error) {
            return asked;
        }
        if let Some(ask) = self.on_play_refused(trans, error) {
            return Err(SessionError::InstanceRefused { error, ask });
        }
        if self.on_creation_refused(trans, error) {
            return Err(SessionError::InstanceRefused {
                error,
                ask: creation::CREATION_ASK,
            });
        }
        if self.state == SessionState::CharacterDeleteSent
            && let Some(pending) = self.pending_delete.filter(|p| p.trans == trans)
        {
            self.pending_delete = None;
            self.delete_outcome = Some(self.finish_delete(pending.index, error));
            self.state = SessionState::Pregame;
            return Ok(Vec::new());
        }
        if self.on_access_key_complete(trans, error)
            || self.on_rename_complete(trans, error)
            || self.on_resend_complete(trans, error)
            || self.on_prefs_complete(trans, error)
            || self.on_redirect_refused(trans, error)
            || self.on_friend_complete(trans, error)
            || self.on_summary_written(trans, error)
        {
            return Ok(Vec::new());
        }
        if self.promo_trans.take_if(|t| *t == trans).is_none() {
            tracing::info!(
                error,
                "account link: an AtoC 3 that answers no request of this session"
            );
            self.dropped = self.dropped.saturating_add(1);
        }
        Ok(Vec::new())
    }

    /// A delete's effect on the list: only `NET_SUCCESS` removes, and it
    /// removes from every parallel list at once so [`Self::select_character`]'s
    /// index keeps naming the card it shows.
    fn finish_delete(&mut self, index: usize, error: u32) -> DeleteOutcome {
        if error != NET_SUCCESS {
            return DeleteOutcome::Refused { error };
        }
        if index < self.names.len() {
            self.names.remove(index);
        }
        if index < self.guids.len() {
            self.guids.remove(index);
        }
        if index < self.places.len() {
            self.places.remove(index);
        }
        self.summaries.removed(index);
        if let Some(view) = self.pregame.as_mut() {
            view.remove(index);
        }
        DeleteOutcome::Deleted { index }
    }

    /// The newest `AtoC` and `CtoA` opcodes on this link, for the log.
    pub(crate) const fn last_opcodes(&self) -> (Option<u16>, Option<u16>) {
        (self.last_in, self.last_out.get())
    }

    /// [`SessionError::OutOfOrder`] with `what` unless the call is `admitted`.
    fn admit(admitted: bool, what: &'static str) -> Result<(), SessionError> {
        if admitted {
            Ok(())
        } else {
            Err(SessionError::OutOfOrder { what })
        }
    }

    /// Encodes one message for the next write, plaintext, and journals it:
    /// a write carries several, so [`Self::encrypted`] cannot tell them apart.
    fn encoded(&self, msg: &CtoA<'_>) -> Result<Vec<u8>, SessionError> {
        let bytes = msg.to_vec(PROVENANCE)?;
        self.last_out.set(Some(msg.opcode()));
        if let Some(sink) = self.journal.as_ref() {
            sink(JournalEntry {
                link: JournalLink::Auth,
                direction: JournalDirection::Out,
                opcode: msg.opcode(),
                len: bytes.len(),
                handling: JournalHandling::Sent,
                value: None,
                payload: None,
            });
        }
        Ok(bytes)
    }

    /// Encrypts one write's already-encoded messages in place.
    ///
    /// A no-op before the ciphers exist, which is unreachable: every call site
    /// is past edge 10. Written as a fallthrough rather than an `expect`
    /// because a panic on a library path is worse than a byte run the driver
    /// will fail to have accepted.
    fn encrypted(&mut self, mut bytes: Vec<u8>) -> Directive {
        if let Some(ciphers) = self.ciphers.as_mut() {
            ciphers.encrypt_outbound(&mut bytes);
        }
        Directive::Send(bytes)
    }
}

/// Replaying a logged `AtoC` transcript into a [`PregameCharacters`]
/// snapshot.
///
/// **A child module rather than a sibling, and that is the point**: it reads
/// `Session::classify` and `Inbound` directly, so the record-to-card
/// mapping and the transaction rules keep one copy.
pub mod transcript;

/// Character creation on this link: `CtoA 41` for the creation instance,
/// `AtoC 9`, and `CtoA 10` for the created character.
pub mod creation;

// Edge 18, Play: `CtoA 10`, then `CtoA 41` for the character's outpost, then
// `AtoC 9` hands the game server to the driver. (Module docs inside: an outer
// doc here would resolve their links in this module's scope.)
pub mod play;

// The played character's summary, `CtoA 9`.
pub mod own_summary;

// The end-to-end flow over three transport seams, with mocks.
pub mod flow;

// The account preference upload, `CtoA 33` + `CtoA 32`.
pub mod account_prefs;
// `AtoC 23`'s file transfer (fileId 10).
pub mod motd;
// The reconnect record on disk (the archive file 11).
pub mod reconnect_data;

// The friend transactions, `CtoA 26` / `12` / `27`.
mod friends;

pub mod access_key;

// Retail's own sends and their order: the `AtoC 1` gate, the automatic
// pregame sends, one flush per step.
mod retail;

#[cfg(test)]
mod tests;
