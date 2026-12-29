//! Replaying a `StoC` packet log into a real [`GameLink`], through a
//! re-encrypting transport double.
//!
//! [`GameLink`]: crate::game::GameLink
//!
//! # THE ONE SENTENCE A READER MUST NOT SKIP
//!
//! **The repack (`transcript/repack.rs`) and [`mod@eden_network::game::decode`] read ONE descriptor
//! table, so `decode ∘ encode` is the identity under any descriptor list,
//! right or wrong. A green replay therefore CANNOT falsify a descriptor
//! list.** It falsifies sequencing, handler logic, the driver's pump and the
//! phase machine, and that is its whole value. Anyone quoting a green replay
//! as evidence that the tables are right is quoting it for the one thing it
//! cannot say.
//!
//! Three controls sit outside that circle, and all three are tests rather than
//! comments:
//!
//! 1. [`TranscriptError::IntHighBytesSet`] — the zero-extension assertion. An
//!    `Int` is `param` wire bytes and a 4-byte **zero-extended** slot in the
//!    struct, so a non-zero high byte means the input is not in the framing
//!    this module assumes. It tests the *premise*, not the table.
//! 2. The `align4` length prediction (*What a short tail means* below),
//!    which tests Eden's descriptor table against the packet logger's
//!    own `fmt_pack_size` column.
//! 3. `every_opcode_the_session_acts_on_is_decodable`, which is what makes the
//!    filter safe rather than lucky, and which expires silently without it.
//!
//! # The data path, and both orders are load-bearing
//!
//! ```text
//! log text
//!   │  P/H line grammar
//!   ▼  (direction, opcode, unpacked-struct bytes, record extent)
//!   │  FILTER: drop !is_decodable(), COUNTED BY OPCODE
//!   ▼
//!   │  REPACK: struct → fields → wire, table-driven
//!   ▼  wire bytes
//!   │  ENCRYPT with the double's server-send context
//!   ▼
//! GameLink::sink().on_notify(conn, DataAvailable(..))
//!   │  GameLink decrypts, GameSession, StreamDecoder, decode
//!   ▼  Message
//! ```
//!
//! **The filter comes before the repack and the repack before the cipher.**
//! RC4 keystream position *is* message order (`crate::game`'s first
//! invariant), so a record that cannot be repacked must never reach the
//! keystream: one skipped or doubled encrypt desynchronises the peer
//! permanently and with no diagnostic.
//!
//! # The log's build selects its opcode numbering
//!
//! A log's `StoC` opcodes are its client's **wire** numbers, and those
//! are per build: 38967/38974 shift canonical `404..=486` up by one
//! (`eden_network::game::build`), so a 38974 log read with 38833's
//! numbering decodes `406` as `ManifestChunk` instead of `LoadMap` — silently.
//! So the replay looks each record up with `ProtocolBuild::recv` under the
//! log's build, and configures the link with the same build. The build
//! comes from the log's `# GW client version <build>` header line
//! ([`replay_log`]) or from the caller ([`replay_log_as`], for
//! `fmt=pkt-2` logs, whose header predates that line); a log
//! with neither, two different builds, or an unknown one is **refused**.
//! Opcodes in [`ReplayCounters::dropped`] are wire numbers.
//!
//! # The log carries the client's UNPACKED STRUCT, not the wire encoding
//!
//! Feeding those bytes to a wire decoder fails **silently**. Worked on `405
//! LoadMap`, whose descriptors are `[0x404, 0x12, 0x204, 0x104, 0x104, 0x805]`:
//! the struct is 36 bytes and the wire form 26, and a record holds 28. The wire
//! walker reads a `u16` opcode out of the struct's `u32` opcode dword — which
//! is `405`, because little-endian — and then reads **every subsequent field
//! two bytes early**, so the map file id does not survive either. 28 ≥ 26, so
//! the walk *succeeds* and leaves two surplus bytes in the `StreamDecoder`;
//! with no length prefix there is nothing to resynchronise from, and the fatal
//! error lands later, on an unrelated opcode. A well-formed wrong message
//! followed by a fatal error somewhere else reads as *"the codec is broken"*.
//!
//! **So this module repacks, and the repack is table-driven** where
//! `eden-client`'s `session::transcript` had to hand-write three. That crate's
//! codec is hand-written per message; this one is not, and
//! [`eden_network::game`]'s table-drivenness pays for the repack: one generic
//! walk covers all 482 decodable opcodes. It **moves bytes between two
//! framings and interprets nothing** — every bound, every width and every walk
//! stays in `eden-network`, so there is one codec and never a second field
//! walk.
//!
//! # What a short tail means, and what a sentinel may therefore claim
//!
//! Assumed: **a missing tail is an artefact of the logger, not evidence that the
//! server sent nothing.** The `StoC` record lengths in a log are
//! `align4(fmt_pack_size)` arithmetic (`len_src = table`), so a record is a
//! computed prefix of a longer struct, and what is missing is always a
//! **suffix**.
//!
//! For a fixed-width opcode the record length is `align4(2 + Σ wire(d))`.
//!
//! Two consequences, and the first is a constraint on prose rather than on a
//! byte:
//!
//! - **A sentinel means *"Eden does not know this value"*, which is true under
//!   either reading of the short tail. It may never be written up as *"the
//!   server sends zero here"*, which is false under this one.**
//! - Zero is the one fill guaranteed to look like a legitimate value, so a
//!   synthesised field is filled **loud** ([`SENTINEL`]) wherever the framing
//!   admits it. It cannot be loud everywhere: a `0xDD` array count declares
//!   3.7 billion elements and a `0xDD`-filled string slot has no terminator,
//!   so those two kinds are synthesised **empty**. Both empty paths are
//!   exercised by synthetic records only.
//!
//! # Names come through EMPTY, and one opcode is the exception
//!
//! **A consequence of the staging policy that no test can go red on**, because
//! an empty string is a legitimate string.
//!
//! `Stager::field` synthesises a **partially present** field whole — half a
//! value is not a value, and splicing a sentinel into the tail of one would
//! produce a number that looks real. For two of the appearance messages
//! the record is short by *less* than one field, so real bytes that the
//! log does hold are discarded with the missing ones:
//!
//! | opcode | struct | record | the field lost | real bytes discarded |
//! |---|---|---|---|---|
//! | `86 ClassMonster` | 52 | 44 | `wstr[8]` at `+0x24` | 8 of the class name |
//! | `89 ClassPlayer` | 92 | 88 | `wstr[32]` at `+0x1C` | **60 of the player name** |
//! | `166 NotifyProfessions` | 16 | 8 | both `Int` slots | none — whole fields |
//!
//! **So in a replay, `86`'s NPC class names and `89`'s player names are
//! empty.** Three opcodes are exceptions — `48`, `155` and `381` — and the
//! table below is the derived list. Anything
//! built on the replay that wants a name takes it from those three and must
//! not expect one from `86` or `89`.
//!
//! **Do not "fix" this by preserving the present half of a truncated field**,
//! and the reason is not only correctness. A partly logged `wstr` is a
//! prefix of a **real player's character name**, and the policy that discards
//! it is the one thing standing between that name and anything Eden renders or
//! logs. `eden-client`'s own repack closes the same route at the same place —
//! *"the name stops at its NUL and the residue is dropped"* — and anything past
//! a string's terminator is neither rendered nor logged. **Here the policy is
//! load-bearing for privacy and merely convenient for correctness**, which is
//! the opposite of how it reads.
//!
//! It belongs in this module rather than in a protocol description because it
//! is a property of the log's truncation and of this module's staging
//! policy, not of the protocol: a live link carries the whole **wire**
//! message, name complete.
//!
//! 92 is the **struct**; on the wire `89` is **25..87** bytes (its `wstr[32]`
//! costs `2 + 2·units` there against 64) — two separate
//! quantities. Whether a name survives is not a property of the message:
//! it is `align4(wire_max)` against the struct, as in the short-tail section.
//!
//! | opcode | what its string is | wire max | `align4` | struct | short by | survives? |
//! |---|---|---|---|---|---|---|
//! | `48 AcctNameData` | an **account-scoped** name | 90 | **92** | 92 | 0 | **yes** |
//! | `155 MonsterUniqueName` | an NPC's unique name | 70 | **72** | 72 | 0 | **yes** |
//! | `381 Character` | **the player's own character name** | 42 | **44** | 44 | 0 | **yes** |
//! | `86 ClassMonster` | an NPC class name | 44 | **44** | 52 | 8 | no |
//! | `89 ClassPlayer` | a player name | 87 | **88** | 92 | 4 | no |
//!
//! The table has 87 decodable rows with a `WStr`, and the per-record reading
//! undercounts — see the per-FIELD note below.
//!
//! **`381` is the player's own character name**. The `0x14` bound is the
//! descriptor's own `param` in `0x1417`, and `units < param` puts the maximum
//! at **19 units**, which is the game's character-name limit.
//!
//! **`48` is account-scoped**.
//!
//! A name survives because `align4(wire_max)` happens to land exactly on the
//! struct size, not because the logger treats the message differently. **So
//! this is a coincidence of arithmetic, not a property of any message**, and a
//! descriptor list changed by one byte would move a row between the halves of
//! that table with nothing going red.
//!
//! **For `48`, `155` and `381` there is no discard at all**: a name, up to 31
//! UTF-16 units, passes through staging whole and reaches the replay intact.
//! For those three the control is the log gating (`EDEN_GAME_PKT`,
//! `.gitignore` refusing `*.pkt.txt`, the log reader refusing an in-repo
//! copy) plus `no_debug_prints_a_payload`.
//!
//! **Per FIELD, 68 opcodes carry a surviving string, not three** (`392`'s
//! new-character name survives in a record a per-record test calls short).
//! The controls are the ones named
//! above plus two: a replay's outputs are numbers only, checked for all 68 by
//! `no_surviving_string_reaches_a_replays_debug`, and the agent feed
//! ([`crate::agent::AgentEvent`]) carries no text.
//!
//! # A record Eden cannot decode is dropped, and the decoder's fatality is not weakened
//!
//! A log record whose opcode has
//! `!Format::is_decodable()` is **dropped and counted**, before the repack and
//! therefore before the cipher. `GameDecodeError::UnknownFormat` stays fatal,
//! in the decoder, unchanged.
//!
//! **Why that is sound and not a workaround: a log is record-framed and a
//! wire is not.** `P` delimits a record and `H` carries its bytes, so the
//! replay knows every record's extent *before* it decodes anything. The
//! injected stream therefore contains only whole, repacked, decodable
//! messages — no residue, no desynchronisation, which is the exact hazard that
//! makes `UnknownFormat` fatal on a live link. **The wall is a property of the
//! wire. This is not on a wire.**
//!
//! The alternative refused by name, because it is what an implementer reaches
//! for: teaching `StreamDecoder` to skip an unknown opcode by a declared
//! length. There is no declared length on the wire, so that mode would be
//! unusable live and would exist solely to serve a fixture — a live-link
//! hazard added for a test.
//!
//! > **Every registered opcode decodes**, so the filter drops only
//! > **unregistered** opcodes; a wrong table row shows up as a
//! > `TranscriptError` or a desync.
//!
//! **The replayed stream is not the log. It is its decodable subset**. Every statement
//! about a replay carries *"of the decodable subset"*.
//!
//! And [`LinkCounters::unhandled`] is **disqualified as an acceptance metric
//! here**: under a filter it counts only what was let through, so dropping
//! more records improves it — a statistic gathered inside the arm that assumes
//! the conclusion. [`ReplayCounters::dropped`] is a first-class counter beside
//! it, by opcode, so the two cannot be confused.
//!
//! [`LinkCounters::unhandled`]: crate::game::LinkCounters::unhandled
//!
//! # What a green replay does NOT evidence
//!
//! It evidences **sequencing, handler logic and the driver's pump, over the
//! decodable subset**. It evidences **nothing** about wire packing — the bytes
//! never crossed a wire — nothing about framing beyond Eden's own encoder,
//! nothing about the connect header, and nothing about Diffie-Hellman or RC4
//! keying. A second instance does not even reach the connect path: it runs on
//! the same socket with no reconnect and no re-key, so that leg exercises
//! [`GameLink::reset_instance`] and nothing about connect or keying.
//!
//! [`GameLink::reset_instance`]: crate::game::GameLink::reset_instance

//!
//! # Why this is a sibling of [`crate::game`] and not a child of it
//!
//! `eden-client`'s `session/transcript.rs` is a **child** module because it
//! reaches `Session::classify` and `Inbound`, which are private. This one
//! reaches nothing private: [`GameLink`], its sink, [`LinkConfig`] and
//! `eden_account::crypto` are all public. Making it a child would claim a
//! privacy dependency that does not exist, and a false precedent costs the
//! next reader an afternoon working out which of the two rules they are under.
//!
//! [`GameLink`]: crate::game::GameLink
//! [`LinkConfig`]: crate::game::LinkConfig
//!
//! # The double's Diffie-Hellman parameters are synthetic, and that is not a shortcut
//!
//! **The log carries no key frame at all**: the connect header, the client
//! public value and the server key frame are not in it.
//!
//! The fallback for that case is to drive `GameSession` directly and leave
//! the driver unexercised. **That fallback is not taken, and the reason is
//! that it is not needed.** The double is an honest server: it chooses its own
//! mask and runs the real exchange over a synthetic key blob. Even with the
//! log's real mask the derived key would be unrelated to anything real,
//! because no retail key blob is in this repository and the client half of the
//! exchange would be synthetic either way — so the mask is arbitrary under
//! both readings, and the primary path exercises the pump, the ordering and
//! the exactly-once discipline the double exists to exercise.
//!
//! # Untrusted input
//!
//! The parser questions, for this module's own parser:
//!
//! - **Minimum valid input.** The empty string: a log with no `P` line
//!   replays nothing and returns an empty [`Replay`].
//! - **Maximum allocation.** One staged struct per record, bounded by
//!   `descriptor::unpacked_size`, itself bounded by `MSG_MAX_BUFFER_SIZE`
//!   (0x2000) at registration; one wire buffer of the same order; and the
//!   link's own bound below that. **Nothing here is sized from a log
//!   field**: an array count is clamped to its descriptor's reserve *and* to
//!   the bytes the record actually holds, and a repeat count to its `param`
//!   *and* to the groups present. The whole log text is the caller's
//!   allocation, not this module's.
//! - **Truncation, unknown opcode, invalid offset.** A malformed `P` or `H`
//!   line is **skipped**, not an error — the log's tail may
//!   be torn. A malformed build line is an error: the numbering hangs on it.
//!   An unregistered or undecodable opcode is dropped and counted. A short
//!   record is staged with sentinels and counted. A record that then
//!   fails to repack or to decode is a [`TranscriptError`], because those
//!   bytes were read from a file and there is no peer to blame.
//!
//! # Personal data
//!
//! The log is real account traffic and **nothing from it enters this
//! repository**. This module opens no file: `log` is the text, supplied by
//! the caller at run time, exactly as `replay_login`'s is and for the same
//! reason. Every test in this file that does not read a real log builds
//! its records from invented values; the one that does is gated on an
//! environment variable, reads the file in place, and asserts only protocol
//! integers — map file ids, spawn coordinates, opcodes and counts.
//!
//! [`ReplayCounters`] carries opcodes, byte counts and record counts and
//! nothing else. No `tracing` call site here
//! takes a payload.
//!
//! # Sources
//!
//! | Source | What was taken |
//! |---|---|
//! | a log, read in place in its `P`/`H` grammar | record extents and instance boundaries |
//! | `eden-client/src/session/transcript.rs` | the `P`/`H` grammar and the repack discipline |

use std::sync::{Arc, Mutex, MutexGuard};

use eden_account::crypto::{
    CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams, KeyExchange, PrivateExponent, SERVER_MASK_LEN,
    SessionCiphers,
};
use eden_account::msg::ctoa::opcode as ctoa;
use eden_network::error::NetworkError;
use eden_network::game::connect::{RAW_FRAME_HEADER_LEN, SERVER_KEY_FRAME_LEN};
use eden_network::game::{
    GameConnectHeader, GameEncodeError, MapLoad, PROVENANCE_MASK, Phase, ProtocolBuild, StocOpcode,
    UnknownBuild,
};
use eden_network::transport::{
    BoxFuture, ConnectionId, FileTransport, NetAddress, SocketNotify, SocketNotifySink,
};

use crate::game::{GameLink, LinkConfig, LinkCounters, LinkError};

mod repack;
use repack::{Repack, StageReport, stage};

// --- The double's parameters ------------------------------------------------

/// The byte a synthesised field is filled with where the framing admits one.
///
/// **Not zero, deliberately.** Zero is the one fill guaranteed to look like a
/// legitimate value; `0xDD` makes any code path that reads a field the log
/// never carried loud rather than silent. See the module docs for the two
/// kinds that cannot take it.
pub const SENTINEL: u8 = 0xDD;

/// The double's Diffie-Hellman blob: version 1, `g = 4`, an odd modulus, and a
/// server public below it.
///
/// **Synthetic, and never usable against a real server.** `DhParams::new`'s
/// predicates are oddness, `N >= 3`, `2 <= g < N` and `0 < B < N` — no
/// primality — so these are legal parameters over which `mod_exp` is well
/// defined, and the RC4 that comes out of them is real RC4. What they are not
/// is secure or retail: **no real key blob is in this repository**, and
/// neither `N` nor `B` may be hard-coded, because both change
/// per build. A caller wanting a live link builds its own
/// [`LinkConfig`]; this exists so that a
/// replay needs no key material from anybody.
fn replay_key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    // `(version, g, N, B)`: two `u32`s then two 64-byte big numbers. Written
    // through an iterator rather than by index so the length relation
    // `8 + 2 * DH_VALUE_LEN == CLIENT_KEY_BLOB_LEN` is the only thing that has
    // to hold, and a change to either constant truncates rather than panics.
    let shape = [1u8, 0, 0, 0, 4, 0, 0, 0]
        .into_iter()
        .chain(std::iter::repeat_n(0xFFu8, DH_VALUE_LEN))
        .chain(std::iter::repeat_n(0x02u8, DH_VALUE_LEN));
    for (slot, byte) in blob.iter_mut().zip(shape) {
        *slot = byte;
    }
    blob
}

/// The double's private exponent. Fixed, so a replay is reproducible.
///
/// Not drawn from the CSPRNG on purpose: determinism is what makes a replay a
/// test, and this exponent protects nothing — see [`replay_key_blob`].
const REPLAY_EXPONENT: [u8; DH_VALUE_LEN] = [0x11; DH_VALUE_LEN];

/// The 20 masked bytes the double sends in its key frame.
///
/// The log carries no key frame, so there is nothing to take this from —
/// see the module docs.
const REPLAY_SERVER_MASK: [u8; SERVER_MASK_LEN] = [0x77; SERVER_MASK_LEN];

/// The key frame's code byte, which the client does not check.
const KEY_FRAME_CODE: u8 = 0x00;

/// The connection the double announces. One socket for the whole log,
/// as in a log.
const REPLAY_CONNECTION: ConnectionId = ConnectionId::new(1);

/// The direction whose records are injected.
const DIRECTION_STOC: &str = "StoC";

/// The direction the instance boundary is read from.
///
/// The account link requests a game instance, and the
/// game link's next opening set belongs to a new instance. The request is `CtoA
/// 41` or `CtoA 37`.
const DIRECTION_CTOA: &str = "CtoA";

/// The log header line naming the client build the log was taken on:
/// the packet logger writes `# GW client version %u` (the build id).
/// `fmt=pkt-2` logs predate the line, so the caller names their build.
const BUILD_LINE_PREFIX: &str = "# GW client version ";

// --- Errors -----------------------------------------------------------------

/// Everything that stops a replay.
///
/// **No variant carries a payload byte** — opcodes, offsets, indices and byte
/// counts only, which is [`LinkError`]'s own rule and `eden-account`'s
/// redaction table's requirement.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TranscriptError {
    /// An `Int` slot's high bytes were not zero.
    ///
    /// **The framing check, and the one that is outside the `decode ∘ encode`
    /// circularity.** An `Int` is `param` wire bytes and a 4-byte
    /// zero-extended slot in the struct, so a non-zero high byte means the
    /// input is not an unpacked struct — most likely wire bytes.
    #[error("StoC {opcode} field {index}: an Int of {param} wire bytes has non-zero high bytes")]
    IntHighBytesSet {
        /// The opcode whose slot failed.
        opcode: u16,
        /// The descriptor's index in the field list.
        index: u32,
        /// The descriptor's `param`, i.e. its wire width.
        param: u32,
    },

    /// The descriptor list is malformed, or the staged struct did not match
    /// it.
    ///
    /// A defect in this module or in [`eden_network::game::table`], never in
    /// the log: the staged struct is built to the descriptor list's own
    /// size, so a walk that disagrees with it disagrees with itself.
    #[error("StoC {opcode}: the staged struct does not match its descriptor list at field {index}")]
    StagedShape {
        /// The opcode being repacked.
        opcode: u16,
        /// Where the walk gave up.
        index: u32,
    },

    /// The wire encoder refused the repacked fields.
    #[error("StoC {opcode} did not encode")]
    Encode {
        /// The opcode being repacked.
        opcode: u16,
        /// The encoder's own complaint.
        #[source]
        source: GameEncodeError,
    },

    /// The log's header names no client build and the caller named none.
    ///
    /// **Refused, never defaulted**: a log's `StoC` opcodes are its
    /// build's **wire** numbers (38967/38974 shift canonical `404..=486` up by
    /// one, `eden_network::game::build`), so replaying one under the wrong
    /// build decodes the wrong rows silently.
    #[error(
        "the log names no client build (no `# GW client version <build>` header line) \
         and none was given; refusing to guess its StoC numbering"
    )]
    BuildNotStated,

    /// A `# GW client version` header line whose value is not a decimal
    /// build id.
    #[error("the log's `# GW client version` header line is not a decimal build id")]
    BuildLineMalformed,

    /// Two different build ids for one log: two header lines, or a
    /// header line and the caller's.
    #[error("the log is named as client build {stated} and as {other}; refusing to pick one")]
    BuildConflict {
        /// The build the log's header names first.
        stated: u32,
        /// The other build: a later header line's, or the caller's.
        other: u32,
    },

    /// The log's build is not one whose numbering is known.
    #[error(transparent)]
    UnknownBuild(#[from] UnknownBuild),

    /// The link failed while the replay was feeding it.
    ///
    /// **A repack defect or a log defect, never a server one** — these
    /// bytes were read from a file, not received, so there is no link to tear down and
    /// nobody to blame for the stream.
    #[error(transparent)]
    Link(#[from] LinkError),
}

// --- The result -------------------------------------------------------------

/// One instance the replay drove the link through, from its opening set to its
/// close.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct Instance {
    /// `405 LoadMap`'s payload: the archive map file id and the spawn point.
    pub map_load: MapLoad,

    /// The phase the link had reached when this instance closed.
    pub phase: Phase,

    /// Records injected during this instance, after the filter.
    pub injected: u64,

    /// `32 Create` records injected during this instance.
    ///
    /// The agent spawns. Decodable, unlike the five opcodes that *dress* an
    /// agent, so this is a count of positions and never of drawn agents.
    pub agent_spawns: u64,
}

impl Instance {
    /// Whether this instance reached `Phase::InWorld` — `398 EnterWorld`
    /// arrived after `405 LoadMap`, so the simulation may start.
    ///
    /// Shorter than comparing `phase` with `Phase::InWorld`.
    #[must_use]
    pub fn reached_world(&self) -> bool {
        self.phase == Phase::InWorld
    }
}

/// What one replay produced.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct Replay {
    /// The instances, in log order. One entry per `405 LoadMap`.
    pub instances: Vec<Instance>,

    /// The phase the link finished in.
    pub phase: Phase,

    /// The counters.
    pub counters: ReplayCounters,
}

impl Replay {
    /// Whether the link finished in `Phase::InWorld`.
    ///
    /// See [`Instance::reached_world`] for why this is a method rather than a
    /// comparison the caller writes.
    #[must_use]
    pub fn reached_world(&self) -> bool {
        self.phase == Phase::InWorld
    }
}

impl Default for Replay {
    /// A replay that has not started. Hand-written because `Phase` has no
    /// `Default` and inventing one for it would be this crate deciding what an
    /// unstarted session looks like for `eden-network`.
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            phase: Phase::Connecting,
            counters: ReplayCounters::default(),
        }
    }
}

/// Counters worth reporting, and the only thing about a replay that may be
/// logged.
///
/// Eden's own diagnostic numbers, with no payload and no identifier.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub struct ReplayCounters {
    /// `StoC` records the log held.
    pub records: u64,

    /// Records repacked, encrypted and injected.
    pub injected: u64,

    /// Records dropped for `!is_decodable()`, **by wire opcode** (the
    /// log's build's numbering), descending by count.
    ///
    /// **A first-class counter and not a footnote.** Under a filter,
    /// [`LinkCounters::unhandled`](crate::game::LinkCounters::unhandled)
    /// counts only what was let through, so dropping more records improves it.
    /// No acceptance criterion may read that number alone.
    pub dropped: Vec<(u16, u64)>,

    /// Fields the log did not carry and the repack synthesised.
    pub synthesised_fields: u64,

    /// Bytes those fields occupy in the staged struct.
    pub synthesised_bytes: u64,

    /// Repeat counts rewritten down to the groups actually present.
    ///
    /// `415 PrefetchBatch` declares 16 entries and the log holds 12.
    /// Copying the 16 makes the decoder demand thirty-two bytes that do not
    /// exist and return `Cursor`, whose meaning on a live link is *"need more
    /// bytes"* — **on a replay that is a stall presenting as a hang**, the
    /// worst diagnostic shape available. So the count is rewritten. That is a
    /// change to the data, so it is counted here and never silent.
    pub repeat_rewrites: u64,

    /// Array counts clamped to the elements the record actually carried.
    ///
    /// This path is exercised by synthetic records only.
    pub array_clamps: u64,

    /// The `CtoS` messages the session emitted, in order: `(opcode, wire
    /// bytes)`, opcode with [`PROVENANCE_MASK`] stripped.
    ///
    /// **Opcodes are comparable against the log's `CtoS` records; lengths
    /// are not**: those are the *unpacked struct's*, while Eden sends the
    /// **wire** form.
    pub sends: Vec<(u16, usize)>,

    /// The link's own counters at the end of the replay.
    pub link: LinkCounters,
}

// --- The replay -------------------------------------------------------------

/// Replays a packet log into a real [`GameLink`].
///
/// `log` is the text of a `fmt=pkt-2` log, supplied by the
/// caller at run time. **Nothing here opens a file**: the composition root
/// reads it, which keeps this a pure transform over a string and keeps the
/// path a runtime input rather than an artefact in the tree.
///
/// A log can hold several instances and this returns them all, in
/// [`Replay::instances`].
///
/// **There is deliberately no second entry point taking a header.** One would
/// be a public function whose parameter the only consumer cannot name, which
/// is the defect this signature exists to remove; the header stays a private
/// parameter of `replay_with_header`, whose one caller is the test that proves
/// the header inert.
///
/// **It takes no connect header.** `GameSession` reads `config.header` at
/// exactly one site — `on_connected`, where `header.to_bytes()` becomes an
/// `Action::SendClear` — and the double **discards both cleartext frames**,
/// having nothing to check them against. So no field of a header can reach any
/// value in [`Replay`], including `map_id`, which a reader would otherwise
/// reasonably expect to matter. `the_connect_header_is_inert_in_a_replay`
/// asserts that by replaying one log under two different headers and
/// requiring the two `Replay`s to be **equal in whole**, so the claim goes red
/// rather than stale if the session ever starts reading the header elsewhere.
///
/// Three things follow, and the second is why this signature is better than
/// one that takes a header the caller cannot build:
///
/// - **A parameter nothing depends on has no consumer.** Asking for one would
///   invite a caller to set `map_id` and believe it did something.
/// - **`GameConnectHeader` carries two GUIDs in the clear.** Requiring one
///   here would put GUID-shaped fields in the composition root, and
///   `eden-cli` cannot name `eden-network` (the crate-boundary check), so it
///   could not construct one without this crate re-exporting the type — a
///   widened surface for a value that does nothing.
/// - A `GameSessionConfig` cannot be taken either: its `client_public` is a
///   product of the Diffie-Hellman the double has to mirror, so it cannot be a
///   caller input. The key blob and the exponent are the double's own; see the
///   module docs.
///
/// **The build comes from the log.** Its `StoC` opcodes are that build's
/// **wire** numbers, so the replay decodes them under the build its header
/// names (`# GW client version <build>`) and refuses a log that names
/// none — [`TranscriptError::BuildNotStated`] — rather than defaulting to the
/// canonical numbering. A log whose header predates that line goes through
/// [`replay_log_as`], where the caller names the build.
///
/// # Errors
///
/// [`TranscriptError`]. A malformed `P` or `H` line is **skipped**, not an
/// error; a record that parses and then fails to repack, encode or decode is a
/// defect worth reporting. A missing, malformed, conflicting or unknown
/// build is refused before anything is replayed.
pub fn replay_log(log: &str) -> Result<Replay, TranscriptError> {
    let build_id = stated_build(log)?.ok_or(TranscriptError::BuildNotStated)?;
    replay_with_header(log, replay_header(build_id))
}

/// [`replay_log`] for a log whose build the caller names: a
/// `fmt=pkt-2` log's header predates the build line.
///
/// # Errors
///
/// As [`replay_log`], and [`TranscriptError::BuildConflict`] when the
/// log's header names a different build than `build_id`.
pub fn replay_log_as(log: &str, build_id: u32) -> Result<Replay, TranscriptError> {
    if let Some(stated) = stated_build(log)?
        && stated != build_id
    {
        return Err(TranscriptError::BuildConflict {
            stated,
            other: build_id,
        });
    }
    replay_with_header(log, replay_header(build_id))
}

/// The build the log's header lines name, if any.
///
/// Every `# GW client version` line is read, not only the first: a log
/// that spans a client restart onto another build names two, and is refused.
fn stated_build(log: &str) -> Result<Option<u32>, TranscriptError> {
    let mut stated: Option<u32> = None;
    for value in log
        .lines()
        .filter_map(|line| line.strip_prefix(BUILD_LINE_PREFIX))
    {
        let build_id = value
            .trim()
            .parse::<u32>()
            .map_err(|_| TranscriptError::BuildLineMalformed)?;
        match stated {
            Some(first) if first != build_id => {
                return Err(TranscriptError::BuildConflict {
                    stated: first,
                    other: build_id,
                });
            }
            _ => stated = Some(build_id),
        }
    }
    Ok(stated)
}

/// The header the double frames and then throws away.
///
/// **Zeros, not invented values** — except `build_id`, the log's build,
/// which selects the wire numbering (`eden_network::game::build`) the link
/// decodes with. The other bytes reach nothing (see [`replay_log`]).
fn replay_header(build_id: u32) -> GameConnectHeader {
    GameConnectHeader {
        build_id,
        world_id: 0,
        map_id: 0,
        player_hash: 0,
        account_uuid: [0; 16],
        character_uuid: [0; 16],
        unknown0: 0,
        unknown1: 0,
    }
}

/// The replay proper, with the header exposed so a test can vary it.
///
/// Private: the header is inert, so there is nothing for a caller to decide.
/// It is a parameter at all only because a claim of inertness that cannot be
/// varied is an assertion rather than a test.
fn replay_with_header(log: &str, header: GameConnectHeader) -> Result<Replay, TranscriptError> {
    // The log's opcodes are this build's wire numbers; the link decodes
    // with the same build, from the same header.
    let build = ProtocolBuild::from_build_id(header.build_id)?;
    let recorder = Arc::new(Recorder::default());
    // Unsizing happens on the assignment; `Arc::clone` would infer the
    // annotated type and fail, which is `crate::game::GameLink::sink`'s note.
    let cloned = Arc::clone(&recorder);
    let transport: Arc<dyn FileTransport> = cloned;
    let link = GameLink::new(
        transport,
        LinkConfig {
            header,
            key_blob: replay_key_blob(),
            exponent: PrivateExponent::new(REPLAY_EXPONENT),
            language: 0,
        },
    )?;
    let sink = link.sink();

    // The double's own half of the exchange, run over the same parameters the
    // link just consumed. RC4 is an XOR stream and both contexts start from
    // the same freshly-keyed state, so applying the *receive* operation here
    // produces exactly what the link's receive context will undo.
    let params = DhParams::from_client_key_blob(&replay_key_blob()).map_err(LinkError::Crypto)?;
    let mut mirror: SessionCiphers =
        KeyExchange::start(&params, &PrivateExponent::new(REPLAY_EXPONENT))
            .accept_server_mask(&REPLAY_SERVER_MASK);

    // Announced through the sink, from "inside connect", exactly as
    // `TcpTransport` does it -- which is how the link learns its
    // `ConnectionId`. The two writes this produces are the connect header and
    // the client's public value, both CLEARTEXT, and both discarded: the
    // double has nothing to check them against.
    recorder.attach(&sink);
    sink.on_notify(REPLAY_CONNECTION, SocketNotify::Connected);
    check(&link)?;
    let _clear_frames = recorder.take_writes();

    // The key frame: a 2-byte raw-frame header and the 20-byte mask. The code
    // byte is unchecked by the client (`connect::RawFrame::ServerKey`).
    let mut key_frame = Vec::with_capacity(RAW_FRAME_HEADER_LEN.saturating_add(SERVER_MASK_LEN));
    key_frame.extend_from_slice(&[KEY_FRAME_CODE, SERVER_KEY_FRAME_LEN]);
    key_frame.extend_from_slice(&REPLAY_SERVER_MASK);
    sink.on_notify(REPLAY_CONNECTION, SocketNotify::DataAvailable(&key_frame));
    check(&link)?;

    let mut out = Replay::default();
    let mut dropped: Vec<(u16, u64)> = Vec::new();
    let mut leg = Leg::default();
    let mut wire = Vec::new();
    let mut staged = Vec::new();

    for packet in packets(log) {
        if packet.direction == DIRECTION_CTOA {
            // A game instance is requested on the account link. The boundary is
            // taken only once a map has loaded, so the request that opened the
            // FIRST instance cannot reset a session that is still handshaking.
            let requested = matches!(
                packet.opcode,
                ctoa::REQUEST_GAME_INSTANCE | ctoa::REQUEST_GUILD_HALL
            );
            if requested && link.map_load().is_some() {
                close_leg(&link, &mut out, &mut leg);
                link.reset_instance();
            }
            continue;
        }
        if packet.direction != DIRECTION_STOC {
            continue;
        }
        out.counters.records = out.counters.records.saturating_add(1);

        // FILTER, before the repack and therefore before the keystream. The
        // record's opcode is a WIRE number under the log's build; the row
        // carries the canonical one.
        let Some(format) = build.recv(packet.opcode).filter(|f| f.is_decodable()) else {
            count_dropped(&mut dropped, packet.opcode);
            continue;
        };

        // REPACK: struct -> fields -> wire, keeping the wire opcode, which the
        // link maps back to the row under the same build.
        let report = stage(format.fields(), &packet.unpacked, &mut staged);
        wire.clear();
        let repack = Repack {
            opcode: packet.opcode,
            fields: format.fields(),
            staged: &staged,
        };
        repack.encode_into(&mut wire)?;
        out.counters.tally(&report);
        leg.injected = leg.injected.saturating_add(1);
        if format.opcode == OPCODE_AGENT_CREATE {
            leg.agent_spawns = leg.agent_spawns.saturating_add(1);
        }
        out.counters.injected = out.counters.injected.saturating_add(1);

        // A stopped link ignores what follows: records past a `421` or `397`
        // would be counted as injected and reach nothing.
        if link.phase() == Phase::Stopped {
            return Err(TranscriptError::Link(LinkError::Stopped {
                phase: Phase::Stopped,
            }));
        }

        // ENCRYPT, exactly once and in order, then deliver as one socket read.
        mirror.decrypt_inbound(&mut wire);
        sink.on_notify(REPLAY_CONNECTION, SocketNotify::DataAvailable(&wire));
        check(&link)?;

        for mut written in recorder.take_writes() {
            mirror.encrypt_outbound(&mut written);
            out.counters.sends.push(sent_opcode(&written));
        }
    }

    close_leg(&link, &mut out, &mut leg);
    dropped.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.counters.dropped = dropped;
    out.counters.link = link.counters();
    out.phase = link.phase();
    Ok(out)
}

/// The agent create message — position, facing and radius, and the one
/// decodable message in the agent-appearance set.
const OPCODE_AGENT_CREATE: u16 = StocOpcode::Create.code();

/// What has accumulated since the last instance boundary.
#[derive(Default)]
struct Leg {
    injected: u64,
    agent_spawns: u64,
}

/// Closes an instance if one loaded a map, and re-arms the accumulator.
///
/// An instance with no `405 LoadMap` produces no [`Instance`] and is not an
/// error: a log may end mid-load, and reporting a leg with no map load as
/// though it had one is the overclaim the two-instance test exists to prevent.
fn close_leg(link: &GameLink, out: &mut Replay, leg: &mut Leg) {
    if let Some(map_load) = link.map_load() {
        out.instances.push(Instance {
            map_load,
            phase: link.phase(),
            injected: leg.injected,
            agent_spawns: leg.agent_spawns,
        });
    }
    *leg = Leg::default();
}

/// Takes the link's latched failure, if it has one.
///
/// Checked after **every** injection rather than at the end: the link latches
/// the first failure and drops the connection, so everything after it decodes
/// garbage, and the first error is the one with the cause in it.
fn check(link: &GameLink) -> Result<(), TranscriptError> {
    match link.take_error() {
        Some(error) => Err(TranscriptError::Link(error)),
        None => Ok(()),
    }
}

/// Adds one to an opcode's drop count.
fn count_dropped(dropped: &mut Vec<(u16, u64)>, opcode: u16) {
    match dropped.iter_mut().find(|(op, _)| *op == opcode) {
        Some((_, count)) => *count = count.saturating_add(1),
        None => dropped.push((opcode, 1)),
    }
}

/// Reads an outbound message's opcode and length, with
/// [`PROVENANCE_MASK`] stripped.
fn sent_opcode(bytes: &[u8]) -> (u16, usize) {
    let opcode = bytes
        .get(..2)
        .and_then(|head| <[u8; 2]>::try_from(head).ok())
        .map_or(0, u16::from_le_bytes);
    (opcode & !PROVENANCE_MASK, bytes.len())
}

impl ReplayCounters {
    /// Folds one record's staging report in.
    fn tally(&mut self, report: &StageReport) {
        self.synthesised_fields = self
            .synthesised_fields
            .saturating_add(u64::from(report.synthesised_fields));
        self.synthesised_bytes = self
            .synthesised_bytes
            .saturating_add(u64::from(report.synthesised_bytes));
        self.repeat_rewrites = self
            .repeat_rewrites
            .saturating_add(u64::from(report.repeat_rewrites));
        self.array_clamps = self
            .array_clamps
            .saturating_add(u64::from(report.array_clamps));
    }
}

// --- The log format -----------------------------------------------------

/// One logged packet: its direction and opcode from the `P` line, and the
/// bytes its `H` lines dumped.
struct Packet<'a> {
    direction: &'a str,
    opcode: u16,
    unpacked: Vec<u8>,
}

/// Yields the log's packets in order, in every direction.
///
/// `P <seq> <dir> <epoch_ms> <tick_ms> <opcode> <hex> <name> <len> <len_src>
/// <pack>` opens a packet and `H <off_hex> <bytes…> |<ascii>|` lines under it
/// carry its bytes. A line that does not
/// parse is skipped rather than failed on: the log's tail may be torn.
///
/// **Unlike `eden-client`'s `replay_login` this keeps every direction**,
/// because the instance boundary is on the account link — see
/// [`DIRECTION_CTOA`].
///
/// `F` lines are never parsed. They are the logger's interpretation and contain
/// errors.
fn packets(log: &str) -> impl Iterator<Item = Packet<'_>> {
    let mut current: Option<Packet<'_>> = None;
    let mut lines = log.lines();
    std::iter::from_fn(move || {
        for line in lines.by_ref() {
            let mut fields = line.split_whitespace();
            match fields.next() {
                Some("P") => {
                    let started = current.take();
                    current = header(fields);
                    if let Some(packet) = started {
                        return Some(packet);
                    }
                }
                Some("H") => {
                    if let Some(packet) = current.as_mut() {
                        packet.unpacked.extend(hex_bytes(fields));
                    }
                }
                _ => {}
            }
        }
        current.take()
    })
    .filter(|packet| !packet.unpacked.is_empty())
}

/// Reads a `P` line's direction and opcode, or `None` for a line too short to
/// be one.
fn header<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<Packet<'a>> {
    // seq, dir, epoch_ms, tick_ms, opcode.
    let _seq = fields.next()?;
    let direction = fields.next()?;
    let _epoch = fields.next()?;
    let _tick = fields.next()?;
    let opcode = fields.next()?.parse::<u16>().ok()?;
    Some(Packet {
        direction,
        opcode,
        unpacked: Vec::new(),
    })
}

/// Reads an `H` line's payload: the offset column, then the run of two-digit
/// hex bytes, stopping at the `|ascii|` column.
///
/// The ascii column is what ends the run — it opens with `|`, which is not a
/// hex pair — so no byte of it is ever read as data.
fn hex_bytes<'a>(fields: impl Iterator<Item = &'a str>) -> impl Iterator<Item = u8> {
    fields.skip(1).map_while(|token| match token.len() {
        2 => u8::from_str_radix(token, 16).ok(),
        _ => None,
    })
}

// --- The transport double ---------------------------------------------------

/// A transport that records what the link wrote and opens no socket.
///
/// `transport/mod.rs` designs the trait for exactly this — *"for a
/// `FileTransport` implemented **outside this crate** — a test double"* — and
/// `eden-store`'s `DeadTransport` is the precedent. It **never notifies from
/// inside `send`**: [`crate::game`]'s module docs record that an
/// implementation which did would deadlock on the mutex the pump already
/// holds.
#[derive(Debug, Default)]
struct Recorder {
    state: Mutex<RecorderState>,
}

#[derive(Default)]
struct RecorderState {
    sent: Vec<Vec<u8>>,
    sink: Option<Arc<dyn SocketNotifySink>>,
}

/// Hand-written because `dyn SocketNotifySink` is not `Debug` — the trait is
/// `Send + Sync` and nothing more, deliberately — and because a derived one
/// would print **enciphered payloads**.
impl core::fmt::Debug for RecorderState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RecorderState")
            .field("writes", &self.sent.len())
            .finish_non_exhaustive()
    }
}

impl Recorder {
    fn lock(&self) -> MutexGuard<'_, RecorderState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Adopts the sink, so the double can deliver reads.
    fn attach(&self, sink: &Arc<dyn SocketNotifySink>) {
        self.lock().sink = Some(Arc::clone(sink));
    }

    /// Everything written since the last call, in write order.
    ///
    /// **Order is what makes this readable at all**: the client's outbound RC4
    /// keystream advances per write, so recovering the plaintext needs the
    /// writes in the order they were enciphered.
    fn take_writes(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.lock().sent)
    }
}

impl FileTransport for Recorder {
    /// Never called: the replay announces through the sink directly, which is
    /// what `TcpTransport` does from inside its own `connect`. Implemented
    /// because the trait requires it.
    fn connect(
        &self,
        _addr: NetAddress,
        notify: Arc<dyn SocketNotifySink>,
    ) -> BoxFuture<'_, Result<ConnectionId, NetworkError>> {
        self.attach(&notify);
        notify.on_notify(REPLAY_CONNECTION, SocketNotify::Connected);
        Box::pin(async move { Ok(REPLAY_CONNECTION) })
    }

    fn send(&self, _conn: ConnectionId, bytes: &[u8]) -> Result<(), NetworkError> {
        self.lock().sent.push(bytes.to_vec());
        Ok(())
    }

    fn disconnect(&self, _conn: ConnectionId) {
        // One lock, and the emptiness is the point: a double that counted here
        // would need a second lock acquisition on a non-reentrant mutex.
        self.lock().sink = None;
    }

    /// The driver never calls this — `crate::game`'s
    /// `the_driver_never_touches_nagling` is the tripwire — so a double that
    /// did anything here would be modelling a call that does not happen.
    fn set_nagling(&self, _conn: ConnectionId, _on: bool) {}
}

#[cfg(test)]
mod tests;
