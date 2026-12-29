//! The game link's driver: a transport, the two RC4 contexts, and the pump
//! that turns [`Action`]s into IO.
//!
//! [`GameSession`] is *"events in, [`Action`]s out, no socket, no clock and no
//! key"*, and `eden_network::game`'s module docs say in terms that **"a driver
//! above it owns the two RC4 contexts"**. This is that driver, and owning
//! those contexts is the whole reason `eden-link` exists: the
//! session is `eden-network`'s and the cipher is `eden-account`'s, and no
//! other crate in the workspace may name both.
//!
//! # The one invariant everything here is shaped around
//!
//! **RC4 is a stateful stream cipher, so keystream position *is* message
//! order.** Every other design choice below follows from that sentence, and
//! none of them is a preference:
//!
//! - Outbound bytes are **encrypted in the order [`GameSession`] emitted
//!   them, exactly once**, on the thread doing the pumping. Encrypting two
//!   sends out of order, or one twice, desynchronises the peer permanently and
//!   with no diagnostic — the server simply decodes garbage.
//! - Inbound bytes are **decrypted exactly once in arrival order**.
//! - **Only the encryption is ordered; the socket write is not.**
//!   `TcpTransport::send` pushes to an unbounded channel that a separate
//!   writer task drains in order, so once a run of bytes has been enciphered
//!   its ordering downstream is already guaranteed and this module buys
//!   nothing by blocking on it.
//!
//! **The arrival-order half is free, and that is a property of the transport
//! rather than of this file.** `TcpTransport` spawns **one reader task per
//! connection**, calling [`SocketNotifySink::on_notify`] sequentially, behind a
//! `oneshot` gate that guarantees [`SocketNotify::Connected`] is delivered
//! before any [`SocketNotify::DataAvailable`]. So the decrypt order is the
//! socket's order by construction. A transport that delivered reads
//! concurrently would break this module, and that is worth stating because
//! nothing in the trait's signature forbids one.
//!
//! # Why there is no runtime, no `Handle`, and no `async fn` here
//!
//! The crate's constraint is *no runtime ownership*, and this module satisfies
//! it by naming no runtime at all — which is stronger than holding a handle,
//! and is also the only option the crate's manifest permits: `eden-link`
//! depends on `thiserror`, `tracing`, `eden-core`, `eden-network` and
//! `eden-account`, so `tokio::runtime::Handle` is not nameable here.
//!
//! **The connect is the composition root's, and it needs no plumbing**,
//! because the transport announces the connection *through the sink* rather
//! than only through its return value: `TcpTransport` calls
//! `on_notify(conn, Connected)` from inside `connect`, before returning, and
//! only then opens the data gate. So [`GameLink`] learns its
//! [`ConnectionId`] from the event and never has to be told:
//!
//! ```text
//! let link = GameLink::new(transport.clone(), config)?;      // sync, no IO
//! handle.block_on(transport.connect(addr, link.sink()))?;    // the root's runtime
//! ```
//!
//! `eden-store`'s file driver reaches the same conclusion from the other side —
//! *"`SocketEvent::Connected` already adopted it, and it arrived first because
//! the transport announces the connection from inside `connect`"*.
//!
//! # Where the work happens, and the cost of putting it there
//!
//! Decryption and the pump run **inside `on_notify`**, on the transport's
//! reader task, under one [`Mutex`]. Two consequences, both deliberate:
//!
//! - **Ordering and exactly-once come out structurally**, from the single
//!   sequential reader, rather than from a queue this module would have to get
//!   right.
//! - **Tests are synchronous and deterministic with no sleeps and no threads**:
//!   a transport double calls `on_notify` and everything — decrypt, decode,
//!   phase advance, the answering `CtoS` — has happened by the time the call
//!   returns. Fixtures are the *only* validation this
//!   crate will get, so determinism is a first-class criterion here and not a
//!   convenience.
//!
//! The cost is that a tokio worker blocks for the duration of the pump. That is
//! bounded — one ≤64 KiB copy, an RC4 pass over it, and a decode bounded by
//! `MAX_MESSAGE_WIRE_BYTES` — and it is the trade `eden-store` declined
//! because its per-read work is a 63 MiB decompression and a CRC. **If this
//! module ever grows work of that size, the answer is `eden-store`'s: a
//! `sync_channel` to a driver thread, whose bounded depth is TCP
//! backpressure.** Recorded so the next reader knows the shape was considered
//! rather than missed.
//!
//! **The lock is held across `FileTransport::send`, and that is safe for a
//! reason worth writing down**: `TcpTransport::send` pushes to an
//! `mpsc::UnboundedSender` and returns — it never calls back into the
//! [`SocketNotifySink`], so there is no path by which writing re-enters
//! `on_notify` and deadlocks on the [`Mutex`] this module already holds. That
//! is a property of the transport, not of the trait: **an implementation that
//! notified synchronously from inside `send` would deadlock here**, and
//! nothing in the signature forbids one. A test double must push bytes from
//! its own call, not from inside `send`.
//!
//! **One copy per read is unavoidable, and it is not a defect.**
//! [`SocketNotify::DataAvailable`] hands over a *shared* borrow of the
//! transport's own buffer and RC4 decrypts in place, so the bytes must be
//! copied before they can be deciphered. That borrow is what lets
//! `eden-network` promise *"no allocation is reachable from the receive
//! path"* one layer down; paying for it here is the right end to pay at.
//!
//! # What this module does NOT do, each for a stated reason
//!
//! - **It does not connect, and [`GameSession`] never asks it to.** This is
//!   an asymmetry with `eden-client`'s account-link machine, which emits a
//!   `Directive::Connect`, and it is deliberate rather than an omission: the
//!   game server's address arrives in `AtoC 9 GameServerInfo`, on transport B,
//!   **above this crate** — so a `Connect` action here would carry an address
//!   this layer has no way to know. The driver is handed a connected socket's
//!   events instead. Written down because the next person to diff the two
//!   state machines will otherwise read the missing variant as a gap.
//! - **It does not touch Nagle's algorithm.** `eden-client`'s account-link
//!   machine emits a `DisableNagling` directive because retail disables it on the **auth** link after opcodes 1 and 2.
//!   [`GameSession`] emits no such action, so this driver does not call
//!   [`FileTransport::set_nagling`]. `tests::the_driver_never_touches_nagling`
//!   fails if the call is added.
//! - **It keeps no clock and sends no heartbeat.** `CtoS 147` is
//!   `MISSION_REQUEST_PREFETCH_MANIFEST`, not a heartbeat. The game ping is
//!   server-driven: the session answers every `StoC 12` with `CtoS 9`
//!   (`eden_network::game::ctos`).
//!
//! # The agent feed, and failing loudly
//!
//! Every decoded message goes through `eden_network::game::typed` inside the
//! pump; the agent-relevant ones are queued as [`AgentEvent`]s (plain `Copy`
//! numbers, no text) for [`GameLink::take_agent_events`], bounded by
//! [`MAX_QUEUED_AGENT_EVENTS`]. Chat is fed the same way: `93` chunks join at
//! their `94`–`97` finalize (`eden_network::game::chat`) and wait for
//! [`GameLink::take_chat_messages`], bounded by [`MAX_QUEUED_CHAT_MESSAGES`];
//! [`GameLink::send_chat`] sends a line. Skill messages (`29`, `91`, `92`, `100`, `101`, `104`, `105`,
//! `207`–`210`, `217`–`219`, `226`–`232`)
//! go to [`GameLink::take_skill_events`], bounded by
//! [`MAX_QUEUED_SKILL_EVENTS`]. A fatal decode error is logged with **the
//! opcode it names and the last one that decoded** and kept in
//! [`LinkCounters::fatal_opcode`] / [`LinkCounters::last_opcode`] — most
//! of the table is Headquarter-grade, and a wrong row shows
//! up as the *next* opcode failing.
//! - **It parses no wire byte.** Every one goes to [`GameSession`], which owns
//!   the parser questions. What this module owes is below.
//!
//! # Untrusted input, for the properties THIS module owns
//!
//! The parser questions, answered for the driver rather than for the codec
//! (`eden_network::game::session`'s own docs answer them for the protocol, and
//! are cited rather than restated):
//!
//! - **Maximum allocation a hostile server can induce.** The session's one
//!   message, the map join's bound (`eden_network::game::map_join`), the
//!   event queues' `MAX_QUEUED_*`, plus **one** scratch buffer here holding a
//!   single socket read.
//!   That buffer is [`Vec::clear`]ed and reused rather than reallocated, and
//!   its size is the transport's read size — a number the transport chooses
//!   and the peer does not. **Nothing here is sized from a wire field.**
//! - **A protocol error.** Latched, the connection dropped, and the link left
//!   [`Phase::Stopped`]. Every [`GameSessionError`] is terminal by the
//!   session's own contract — with no length prefix nothing can be skipped —
//!   so there is no recover-and-continue path to get wrong.
//! - **An error with nobody to return it to.** A failure inside `on_notify`
//!   has no caller: the transport's reader task is not going to handle a
//!   protocol fault. So it is **latched** into [`GameLink::take_error`] and the
//!   waiters are woken. A driver that only logged it would leave
//!   [`GameLink::wait_for_map`] blocking until its timeout on a link that had
//!   already failed.
//! - **Being asked to send plaintext where ciphertext is required.** Refused,
//!   not sent. [`Action::Send`] before the ciphers exist is unreachable —
//!   every send site in the session is past the key frame — but the failure
//!   direction matters more than the reachability: writing an unencrypted
//!   message into an encrypted stream is silent on this side and fatal on the
//!   other, so this latches an error and writes nothing.
//!
//! # Redaction
//!
//! `crates/eden-account/src/lib.rs` holds the canonical table. Two rows reach
//! this module and both are handled by types it does not print:
//! [`GameConnectHeader`] carries both GUIDs **in the clear on this wire** and
//! redacts them in its own `Debug`, and `Action`'s hand-written `Debug` prints
//! byte counts rather than payloads. **No `tracing` call site here takes a
//! payload, a GUID or key material** — the events carry phases, byte counts
//! and error kinds only.

mod feeds;
mod handle;
mod misc;
mod orders;
mod pump;

use feeds::Feeds;

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use eden_account::crypto::{CryptoError, DhParams, KeyExchange, SessionCiphers};
use eden_core::journal::{
    JournalDirection, JournalEntry, JournalHandling, JournalLink, JournalPayload, JournalSink,
    payload_limit,
};
use eden_network::error::NetworkError;
use eden_network::game::PROVENANCE_MASK;
use eden_network::game::decode::Message;
use eden_network::game::map_join::MapJoin;
pub use eden_network::game::map_join::MapJoinEvent;
use eden_network::game::session::{
    Action, Event, GameSession, GameSessionConfig, GameSessionError, sequencing_opcodes,
};

// What a composition root needs to build a [`LinkConfig`] and read the link's
// state without naming `eden-network`/`eden-account`.
pub use eden_account::crypto::{CLIENT_KEY_BLOB_LEN, PrivateExponent};
pub use eden_network::game::build::NEWEST_KNOWN_BUILD;
pub use eden_network::game::connect::GameConnectHeader;
pub use eden_network::game::session::{MapLoad, Phase};
// The chat feed's plain data ([`GameLink::take_chat_messages`]): every text
// and name type redacts its `Debug`.
pub use eden_network::game::chat::{ChatMessage, ChatSender, MAX_CHAT_TEXT_UNITS};
pub use eden_network::game::typed::{ChatText, CommChannel, GuildTag, SenderName};
// `421`'s destination ([`GameLink::take_redirect`]); `Debug` redacts it.
pub use eden_network::game::typed::Redirect;
// The skill feed's plain data ([`GameLink::take_skill_events`]): numbers only.
pub use eden_network::game::typed::{
    HOT_KEYS, HotKeyBar, SKILL_BITS_WORDS, SkillBits, SkillId, SkillKey, SkillMessage,
};
// The party feed's plain data ([`GameLink::take_party_events`]): numbers only.
pub use eden_network::game::typed::{InvitationEvent, MemberEvent, PartyMessage};
// `CtoS 165`'s two values ([`GameLink::party_select_mission`]).
pub use eden_network::game::ctos::{SELECT_MISSION_ASK, SELECT_MISSION_COMMIT};
// The buff feed's plain data ([`GameLink::take_buff_events`]): numbers only.
pub use eden_network::game::typed::{AgentId as BuffAgentId, BuffMessage};
// The inventory feed's plain data ([`GameLink::take_item_events`]) and its
// orders ([`GameLink::item_order`]).
/// The connect handoff's character key digest.
pub use eden_network::digest::sha256;
pub use eden_network::game::ctos::{GameOrder, ItemOrder, TradeOrder, TransactOrder, TransactSide};
pub use eden_network::game::typed::{
    ItemDetailHigh, ItemDetailLow, ItemMessage, MissionMessage, PvpSpecEntry, QuestMarker,
    QuestMessage, TitleInv, TitleMessage, TradeMessage,
};
// The observer window's list (`413`, carried in [`ItemMessage`]).
pub use eden_network::game::typed::{OBSERVE_TEAM_BYTES, ObserveGameEntry, ObserveTeam};
// The team-party table (`428`–`430`, [`ItemMessage::TeamParty`]): its three
// `MiscMessage` arms.
pub use eden_network::game::typed::MiscMessage;
// `369`/`372`'s entry, for the Tournament window.
pub use eden_network::game::typed::AutoTournEntry;
// The interaction dialog's messages, carried in [`ItemMessage`].
pub use eden_network::game::typed::{InteractMessage, InteractSource};
// The merchant window's messages ([`ItemMessage::Service`]).
pub use eden_network::game::typed::{
    CharacterMisc, HeroListEntry, ShakeAt, TransactionEvent, WordList,
};
// `212` / `213` (the Signet of Capture dialog).
pub use eden_network::game::typed::CharacterSignal;
// The creation instance's sends and answers ([`GameLink::create_character`],
// [`GameLink::created_character`]). The
// name and the `Guid` redact their `Debug`.
pub use eden_network::game::creation::{
    CreateCharacter, CreateFlags, CreatedCharacter, CreationName, CreationRejected, EQUIP_SLOTS,
    ProfessionPreview,
};

use eden_network::game::chat::ChatAccumulator;
use eden_network::game::typed::GameMessage;
use eden_network::transport::{ConnectionId, FileTransport, SocketNotify, SocketNotifySink};

use crate::agent::{AgentEvent, MapPoint};
use crate::kinds::KindEvent;
use crate::own_state::OwnState;

/// The most agent events the link holds for a consumer that has not taken
/// them. A whole instance load is ~1,500 messages; past the bound the oldest
/// are dropped and counted ([`LinkCounters::agent_events_dropped`]), so a
/// consumer that never drains cannot grow the link without bound.
pub const MAX_QUEUED_AGENT_EVENTS: usize = 16_384;

/// The most finalized chat messages the link holds for a consumer that has
/// not taken them: retail's chat log size, `0x200`. Past it the oldest is
/// dropped and counted ([`LinkCounters::chat_messages_dropped`]).
pub const MAX_QUEUED_CHAT_MESSAGES: usize = 0x200;

/// The most skill events the link holds for a consumer that has not taken
/// them. **Eden's bound, not retail's** — the client applies each one to its
/// bar state as it arrives; this only stops a consumer that never drains
/// from growing the link. Past it the oldest is dropped and counted
/// ([`LinkCounters::skill_events_dropped`]).
pub const MAX_QUEUED_SKILL_EVENTS: usize = 4096;

/// The most class records the link holds for a consumer that has not taken
/// them. **Eden's bound**: an instance has one record per NPC kind and per
/// player slot, a few hundred at most; past it the oldest is dropped and
/// counted ([`LinkCounters::kind_events_dropped`]) — a dropped record leaves
/// its agents undrawn, so a non-zero count is a defect to report.
pub const MAX_QUEUED_KIND_EVENTS: usize = 4096;

/// The most party events the link holds for a consumer that has not taken
/// them. **Eden's bound**: a party stream is a few dozen messages; past it
/// the oldest is dropped and counted ([`LinkCounters::party_events_dropped`]).
pub const MAX_QUEUED_PARTY_EVENTS: usize = 1024;

/// The most buff messages the link holds for a consumer that has not taken
/// them. **Eden's bound**: past it the oldest is dropped and counted
/// ([`LinkCounters::buff_events_dropped`]).
pub const MAX_QUEUED_BUFF_EVENTS: usize = 4096;

/// The most inventory messages the link holds for a consumer that has not
/// taken them. **Eden's bound**: a login's item stream is a few thousand
/// messages; past it the oldest is dropped and counted
/// ([`LinkCounters::item_events_dropped`]) — a dropped message leaves a slot
/// stale, so a non-zero count is a defect to report.
pub const MAX_QUEUED_ITEM_EVENTS: usize = 8192;

/// The most map messages held (exploration bits, others' compass strokes
/// and pings). **Eden's bound**: a continent's `138` chunks are a few dozen;
/// past it the oldest is dropped and counted
/// ([`LinkCounters::map_events_dropped`]).
pub const MAX_QUEUED_MAP_EVENTS: usize = 4096;

// The map surfaces' feed ([`GameLink::take_map_events`]): numbers only.
pub use eden_network::game::typed::{MapMessage, MapPointBits};

/// The most cinematic messages held. **Eden's bound**: a script is a few
/// `260` chunks; past it the oldest is dropped.
pub const MAX_QUEUED_CINEMATIC_EVENTS: usize = 1024;

// The cinematic's feed ([`GameLink::take_cinematic_events`]).
pub use eden_network::game::typed::CinematicMessage;

/// The most `262` ring indices held: the client's ring has 16 slots,
/// so older reports name lines already overwritten.
pub const MAX_QUEUED_UNDELIVERED: usize = 16;

/// A reader notify this slow (lock wait or handling) is reported.
const SLOW_NOTIFY: Duration = Duration::from_secs(1);

/// The most `411` music cues held. **Eden's bound**: a cue only sets the music
/// event, so a flood keeps the newest.
pub const MAX_QUEUED_MUSIC_CUES: usize = 64;

/// The most guild messages held (`crate::guild`'s feed). **Eden's
/// bound**: a load sends a handful; a roster a few hundred. A flood keeps the
/// newest.
pub const MAX_QUEUED_GUILD_EVENTS: usize = 4096;

// The guild table's feed ([`GameLink::take_guild_events`]); every `Guid`
// in it redacts its `Debug`.
pub use eden_network::game::typed::{GuildData, GuildKey, GuildMisc, GuildStat, MemberUpdate};

/// The party window's feed ([`GameLink::take_party_events`]): numbers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PartyEvent {
    /// A membership or signal message (`StoC` 450–467); `434 Assign`'s flag
    /// comes as [`PartyMessage::Leadership`].
    Message(PartyMessage),
    /// `34 Reporter`'s agent: the player's controlled character
    /// (the controlled agent in the party window's tests).
    Controlled(u32),
}

/// What the driver needs that it may not invent.
///
/// Four fields, and the split from [`GameSessionConfig`] is deliberate: this
/// crate owns the **Diffie-Hellman lifecycle**, so it takes the key blob and
/// the exponent and computes the public value the session needs, rather than
/// making a caller do a key exchange to fill in a config field.
///
/// # Why the session's `request_players_blob` is not re-exposed here
///
/// It defaults to zero. Re-declaring it here would put **two copies of one
/// fact** in the tree to expose a value nobody has a reason to set, since the
/// one server implementation available ignores it. A caller that needs it can
/// be given a constructor taking a [`GameSessionConfig`] on the day there is
/// something to put in it.
pub struct LinkConfig {
    /// The 64-byte connect payload. `build_id` is build-coupled; `map_id`,
    /// `world_id`, `player_hash` and the two GUIDs come from
    /// `AtoC 9 GameServerInfo` and the account link.
    pub header: GameConnectHeader,

    /// The client's embedded 136-byte DH blob — `(version, g, N, B)`.
    ///
    /// **`N` and `B` change per build**, so neither may be
    /// hard-coded, which is why this is a parameter and not a
    /// constant.
    ///
    /// Assumed by a caller that supplies the account link's blob here: the two links share
    /// it. This module cannot check that.
    pub key_blob: [u8; CLIENT_KEY_BLOB_LEN],

    /// The DH private exponent `r`, 64 bytes.
    ///
    /// `PrivateExponent::random` draws one from the OS CSPRNG; a test passes a
    /// fixed vector so the whole exchange is reproducible.
    pub exponent: PrivateExponent,

    /// The text language the load names
    /// ([`GameSessionConfig::language`]; `0` is English).
    pub language: u8,
}

impl core::fmt::Debug for LinkConfig {
    /// Hand-written: the blob is 136 bytes of key material, the exponent is a
    /// secret whose own `Debug` prints nothing, and the header holds two
    /// GUIDs. Only the build id is safe to print, and
    /// [`GameConnectHeader`]'s own `Debug` is what decides that.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkConfig")
            .field("header", &self.header)
            .finish_non_exhaustive()
    }
}

/// Everything that stops the link.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LinkError {
    /// The key blob did not parse, or the exchange failed.
    #[error(transparent)]
    Crypto(#[from] CryptoError),

    /// The session refused a message. **Terminal by the session's contract.**
    #[error(transparent)]
    Session(#[from] GameSessionError),

    /// The transport refused a write.
    #[error(transparent)]
    Transport(#[from] NetworkError),

    /// An action needed a connection and there was none.
    #[error("the link has no open connection")]
    NotConnected,

    /// The session asked for an encrypted send before the ciphers existed.
    ///
    /// Unreachable through [`GameSession`] as written — every send site is
    /// past the key frame. It exists because the alternative to refusing is
    /// **writing an unencrypted message into an encrypted stream**, which is
    /// silent here and fatal at the peer.
    #[error("an encrypted send was requested before the key exchange completed")]
    NotKeyed,

    /// [`GameLink::wait_for_map`] gave up.
    #[error("timed out after {waited:?} in phase {phase:?}")]
    TimedOut {
        /// How long the caller waited.
        waited: Duration,
        /// Where the link had got to.
        phase: Phase,
    },

    /// The link stopped without reaching the requested state.
    #[error("the link stopped in phase {phase:?}")]
    Stopped {
        /// The phase it stopped in.
        phase: Phase,
    },
}

/// Counters worth reporting, and the only thing about a link that may be
/// logged.
///
/// Eden's own diagnostic numbers. No payload, no identifier.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub struct LinkCounters {
    /// Bytes handed to the transport, after encryption.
    pub sent: u64,
    /// Bytes taken off the socket, before decryption.
    pub received: u64,
    /// Messages the session decoded.
    pub decoded: u64,
    /// Messages the session had no use for. **Not an error count** — the link
    /// carries 133 opcodes and the session acts on eight.
    pub unhandled: u64,
    /// Agent events dropped at [`MAX_QUEUED_AGENT_EVENTS`].
    pub agent_events_dropped: u64,
    /// Chat messages dropped at [`MAX_QUEUED_CHAT_MESSAGES`].
    pub chat_messages_dropped: u64,
    /// Chat messages dropped whole at [`MAX_CHAT_TEXT_UNITS`] (Eden's
    /// accumulator cap; retail has none).
    pub chat_overflowed: u64,
    /// Skill events dropped at [`MAX_QUEUED_SKILL_EVENTS`].
    pub skill_events_dropped: u64,
    /// Class records dropped at [`MAX_QUEUED_KIND_EVENTS`].
    pub kind_events_dropped: u64,
    /// Party events dropped at [`MAX_QUEUED_PARTY_EVENTS`].
    pub party_events_dropped: u64,
    /// Buff messages dropped at [`MAX_QUEUED_BUFF_EVENTS`].
    pub buff_events_dropped: u64,
    /// Inventory messages dropped at [`MAX_QUEUED_ITEM_EVENTS`].
    pub item_events_dropped: u64,
    /// Map messages dropped at [`MAX_QUEUED_MAP_EVENTS`].
    pub map_events_dropped: u64,
    /// Cinematic messages dropped at [`MAX_QUEUED_CINEMATIC_EVENTS`].
    pub cinematic_events_dropped: u64,
    /// Undelivered-message notices dropped at [`MAX_QUEUED_UNDELIVERED`].
    pub undelivered_dropped: u64,
    /// Music cues dropped at [`MAX_QUEUED_MUSIC_CUES`].
    pub music_cues_dropped: u64,
    /// Guild messages dropped at [`MAX_QUEUED_GUILD_EVENTS`].
    pub guild_events_dropped: u64,
    /// Decoded messages the typed layer refused (table and typed layer
    /// disagreeing). Expected zero; a test pins it.
    pub typed_errors: u64,
    /// The opcode of the last message that decoded.
    pub last_opcode: Option<u16>,
    /// The opcode a fatal decode error named, if one did — **the loud half of
    /// a failure**: with no length prefix the usual cause of a bad opcode is
    /// a wrong descriptor list for [`Self::last_opcode`].
    pub fatal_opcode: Option<u16>,
}

/// The driver: a transport, the cipher lifecycle, and the pump.
///
/// Construct with [`GameLink::new`], hand [`GameLink::sink`] to the
/// transport's `connect`, and read the result out with
/// [`GameLink::wait_for_map`] or the accessors. Cloning is deliberate and
/// cheap: every clone shares one session and one pair of RC4 contexts.
#[derive(Clone, Debug)]
pub struct GameLink {
    shared: Arc<Shared>,
}

impl GameLink {
    /// A link that has not connected.
    ///
    /// Runs the Diffie-Hellman half that must happen before the first byte
    /// goes out — `DhParams::from_client_key_blob`, then `KeyExchange::start`
    /// — and hands the resulting public value to the session, which frames it
    /// as the client-public raw frame. **No IO happens here**, which is what
    /// makes the failure modes of a malformed key blob testable without a
    /// socket.
    ///
    /// # Errors
    ///
    /// [`LinkError::Crypto`] if the 136-byte blob does not parse;
    /// [`LinkError::Session`] (`UnknownBuild`) if the header's `build_id` has
    /// no known opcode numbering — refused before any IO, never defaulted.
    pub fn new(transport: Arc<dyn FileTransport>, config: LinkConfig) -> Result<Self, LinkError> {
        // Destructured rather than borrowed field by field, so the move is
        // visible: `config` is CONSUMED, and the 136-byte blob and the private
        // exponent are dropped the moment the exchange exists. A `&LinkConfig`
        // would leave both alive in the caller for as long as it kept the
        // struct, which is the opposite of what key material wants.
        let LinkConfig {
            header,
            key_blob,
            exponent,
            language,
        } = config;
        let params = DhParams::from_client_key_blob(&key_blob)?;
        let exchange = KeyExchange::start(&params, &exponent);
        let client_public = exchange.client_public().as_le_bytes().to_vec();
        let mut session = GameSessionConfig::new(header, client_public);
        session.language = language;
        let session = GameSession::new(session)?;
        Ok(Self {
            shared: Arc::new(Shared {
                transport,
                state: Mutex::new(State {
                    session,
                    exchange: Some(exchange),
                    ciphers: None,
                    conn: None,
                    error: None,
                    scratch: Vec::new(),
                    counters: LinkCounters::default(),
                    feeds: Feeds::default(),
                    map_join: MapJoin::new(),
                    journal: None,
                    blocks: None,
                }),
                changed: Condvar::new(),
            }),
        })
    }
}

/// The shared half: one session, one pair of ciphers, one connection.
#[derive(Debug)]
struct Shared {
    transport: Arc<dyn FileTransport>,
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    session: GameSession,
    /// Held from [`GameLink::new`] until `Action::ServerKey` consumes it.
    exchange: Option<KeyExchange>,
    ciphers: Option<SessionCiphers>,
    conn: Option<ConnectionId>,
    error: Option<LinkError>,
    /// Reused across reads. Never sized from a wire field — see the module
    /// docs' allocation answer.
    scratch: Vec<u8>,
    counters: LinkCounters,
    /// What the decoded messages left for the consumers.
    feeds: Feeds,
    /// The map id <-> map file messages, until
    /// [`GameLink::take_map_join_events`]; bounded by `MapJoin` itself.
    map_join: MapJoin,
    /// The live journal ([`GameLink::set_journal`]).
    journal: Option<JournalSink>,
    /// The Packet Logger's block list
    /// ([`GameLink::set_block_list`]).
    blocks: Option<Arc<crate::block_list::BlockList>>,
}

impl core::fmt::Debug for State {
    /// Hand-written, and `scratch` is why.
    ///
    /// **A derived `Debug` prints the scratch buffer, which holds the last
    /// socket read — decrypted.** That is the server's key mask during the
    /// handshake and, from `381 Character` onward, a character name in the
    /// clear. Both are `eden-account`'s redaction table's business, and a
    /// `GameLink` formatted into a log line is exactly where they would
    /// otherwise appear with nothing between them and the log.
    ///
    /// Found by `tests::no_debug_prints_key_material_or_a_guid` the moment the
    /// buffer stopped being emptied after use — so the leak was reachable
    /// before that change too, on any read where the buffer was non-empty at
    /// formatting time. The test is what makes this checkable rather than
    /// remembered.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("State")
            .field("phase", &self.session.phase())
            .field("keyed", &self.ciphers.is_some())
            .field("connected", &self.conn.is_some())
            .field("failed", &self.error.is_some())
            .field("buffered", &self.scratch.len())
            .field("counters", &self.counters)
            .field("queued_events", &self.feeds.events.len())
            .field("chat", &self.feeds.chat)
            .field("queued_chat", &self.feeds.chat_messages.len())
            .field("queued_skill", &self.feeds.skill_events.len())
            .field("queued_kinds", &self.feeds.kind_events.len())
            .field("queued_party", &self.feeds.party_events.len())
            .field("redirect", &self.feeds.redirect.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
