//! Replaying a logged, already-decrypted `AtoC` transcript into a
//! [`PregameCharacters`] snapshot.
//!
//! This is a **child module of [`super`] on purpose**: it reaches
//! `Session::classify` and `Inbound`, which are private to the session
//! machine, so the record-to-card mapping, the summary decode and the
//! transaction rules have exactly **one** copy in this crate. The rule
//! *"two copies of one fact means either can rot independently"* is the reason;
//! a sibling module would have needed those items made `pub(crate)` and would
//! then have been free to drift from them.
//!
//! # The snapshot is polled at the transaction boundary, not subscribed to
//!
//! `AtoC 7` and `AtoC 17` announce nothing by themselves. So there is no
//! "character list complete" event to wait for and none is invented here:
//! records accumulate silently and the snapshot appears at `AtoC 3` on the login
//! transaction, exactly as [`Session`] does it.
//!
//! # The log carries the UNPACKED message struct, not the wire encoding
//!
//! **This is the fact that decides the module's shape.** Feeding the `H`
//! bytes to Eden's own decoder fails: `AtoC::decode` reads the **wire**
//! grammar, where a `wstr` is a `u16` unit count followed by that many units
//! and an `arr` is a `u16` byte count followed by that many bytes. The `H`
//! bytes are the unpacked struct, where a string is a fixed
//! NUL-terminated buffer and an array is a count, two padding bytes, and a
//! fixed reserve.
//!
//! **So this module repacks.**
//! The layouts below are `eden_account::msg::atoc`'s own `+0x..` doc comments;
//! the repack moves bytes between two framings and **interprets nothing**.
//! Every bound, every UTF-16 decode and the whole summary parse still happen in
//! `eden-account`, so there is one decoder.
//!
//! # Personal data
//!
//! A log is real account traffic. Three rules hold here:
//!
//! - **The name stops at its NUL.** `repack_character` emits the units before
//!   the NUL and nothing after it, so the residue cannot reach a
//!   `CharacterName` and cannot be rendered.
//! - **No error here carries a value.**
//!   [`TranscriptError`](crate::session::transcript::TranscriptError)'s
//!   variants carry opcodes, offsets and byte counts, which is
//!   [`SessionError`]'s own rule.
//! - **Every test below is synthetic.** The bytes are constructed in this file
//!   from invented names, exactly as `pregame.rs`'s tests are.

use eden_account::msg::atoc::opcode;
use eden_account::msg::{AtoC, AtoCError, Guid, NET_SUCCESS};
use eden_core::{Cursor, CursorError};

use super::{Inbound, Session, SessionError};
use crate::pregame::PregameCharacters;

// --- The logged (unpacked) struct layouts -----------------------------------
//
// Field offsets are `eden_account::msg::atoc`'s own `+0x..` doc comments. Only
// the sizes of the two fixed slots are stated here, because the wire type
// carries a *bound* where the struct carries a *reserve* and the decoder needs
// the first.

/// A `u32` opcode heads every unpacked struct where the wire carries a `u16`.
///
/// The single most consequential difference between the two framings, and the
/// one that makes the raw `H` bytes decode as the wrong message entirely.
const UNPACKED_OPCODE_LEN: usize = 4;

/// `wchar_t name[20]` at `+0x1c` — 20 units, NUL-terminated, **no** count.
///
/// The bound is the wire type's: `atoc`'s `NAME_BOUND` is 20 and `read_wstr`
/// requires `units < bound`, so a name filling all twenty units with no
/// terminator is refused **by the decoder** rather than here. That is
/// deliberate — the bound has one home.
const NAME_SLOT_UNITS: usize = 20;

/// `u8 summary[64]` at `+0x48`. The count at `+0x44` is 62 and
/// `CharacterSummary::parse` requires exactly that; the two spare slots are why
/// the reserve and the length differ.
const SUMMARY_SLOT_BYTES: usize = 64;

/// `u8 features[200]` at `+0x48` of `AtoC 17`, per `AccountInfo::features`'
/// *"at most **200** bytes (`FEATURES_RESERVE`)"*.
const FEATURES_SLOT_BYTES: usize = 200;

/// The two bytes between an array's count and its data in the unpacked struct.
///
/// `+0x44` count, `+0x46` padding, `+0x48` data. Stepped over rather than read.
const ARRAY_COUNT_PADDING: usize = 2;

// --- Errors -----------------------------------------------------------------

/// Everything that stops a replay.
///
/// **No variant carries a value** — see the module docs. An opcode, an offset
/// and a byte count are all protocol metadata.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TranscriptError {
    /// A logged struct ended before a field the repack had to read.
    #[error("the logged AtoC {opcode} struct is truncated")]
    Truncated {
        /// The opcode whose struct was short.
        opcode: u16,
        /// The cursor error naming the offset and the shortfall.
        #[source]
        source: CursorError,
    },

    /// An array's count exceeded the fixed slot the struct reserves for it.
    #[error("the logged AtoC {opcode} array declares {count} bytes in a {slot}-byte slot")]
    ArrayOverSlot {
        /// The opcode whose array was over its slot.
        opcode: u16,
        /// The count the struct declared.
        count: usize,
        /// The slot's size.
        slot: usize,
    },

    /// The repacked message did not decode.
    ///
    /// **A repack defect or a log defect, never a server one** — these
    /// bytes were read from a log, not received, so there is no link to tear down.
    #[error(transparent)]
    Decode(AtoCError),

    /// The session machine refused the message.
    #[error(transparent)]
    Session(#[from] SessionError),
}

// --- The result -------------------------------------------------------------

/// What one replay produced.
///
/// The three counters are the only thing about a transcript that may be logged.
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct Transcript {
    /// The snapshot, once the login transaction completed.
    ///
    /// `None` if the log carried no login transaction, or one that never
    /// completed. **An empty list after a completed transaction is a valid
    /// state and is `Some`** — see [`PregameCharacters`].
    pub pregame: Option<PregameCharacters>,

    /// How many `AtoC` packets the log carried.
    pub packets: u64,

    /// How many of them the login transaction had no use for.
    ///
    /// Not an error count, and it is normally the large one: the link is a
    /// subscription feed.
    pub skipped: u64,
}

// --- The replay -------------------------------------------------------------

/// Rebuilds the pregame snapshot from a logged `AtoC` transcript.
///
/// `log` is the text of a `fmt=pkt-2` packet log, supplied by the
/// caller at run time. Nothing here opens a file: the composition root reads
/// it, which keeps this function a pure transform over a string and keeps the
/// path a runtime input rather than an artefact in the tree.
///
/// Only `AtoC` packets are read, and of those only the three opcodes the login
/// transaction is assembled from. `H` lines are the only source of bytes;
/// the log's `F` interpretation lines are never parsed.
///
/// # Errors
///
/// [`TranscriptError`]. A malformed `P` or `H` line is **skipped**, not an
/// error — a log's tail may be torn — but a packet that
/// parses and then fails to repack or decode is a defect worth reporting.
pub fn replay_login(log: &str) -> Result<Transcript, TranscriptError> {
    let mut out = Transcript::default();
    let mut login = Login::default();
    let mut wire = Vec::new();

    for packet in packets(log) {
        out.packets = out.packets.saturating_add(1);
        wire.clear();
        if !repack(packet.opcode, &packet.unpacked, &mut wire)? {
            out.skipped = out.skipped.saturating_add(1);
            continue;
        }
        let mut cur = Cursor::new(&wire);
        let message = AtoC::decode(&mut cur).map_err(TranscriptError::Decode)?;
        if !login.apply(Session::classify(&message)?)? {
            out.skipped = out.skipped.saturating_add(1);
        }
    }

    out.pregame = login.pregame;
    Ok(out)
}

/// The login transaction, accumulating.
///
/// The one place this differs from [`Session`] is that the machine **allocates**
/// its transaction id and a replay must **discover** it: the first `AtoC 7`
/// names it. Everything after that is [`Session::apply`]'s rule applied to a
/// logged stream — records and account info buffer, the snapshot is built at
/// the transaction's completion, and it is never rebuilt from a later one.
#[derive(Default)]
struct Login {
    trans: Option<u32>,
    territory: u32,
    billing: u32,
    features: Vec<u32>,
    have_account: bool,
    cards: Vec<crate::pregame::CharacterCard>,
    pregame: Option<PregameCharacters>,
}

impl Login {
    /// Applies one classified message. `Ok(false)` means it was not this
    /// transaction's business.
    ///
    /// # Errors
    ///
    /// [`SessionError::LoginRefused`], for the same reason [`Session`] raises
    /// it: a login transaction that completes with a non-zero net error
    /// delivered no account and there is nothing to render. A logged one is
    /// no different — the transcript holds a refusal, and reporting it is
    /// more useful than silently producing no snapshot.
    fn apply(&mut self, inbound: Inbound) -> Result<bool, SessionError> {
        if self.pregame.is_some() {
            // Built already. `AtoC 17`'s re-select instance is reduced — both
            // ownership words zero and an empty access feature array — so a
            // second pass would show the account losing every entitlement.
            // `PregameCharacters` has no setter, and this is the same refusal
            // one layer up.
            return Ok(false);
        }
        match inbound {
            Inbound::Character { trans, card, .. } => {
                let login = *self.trans.get_or_insert(trans);
                if trans != login {
                    return Ok(false);
                }
                self.cards.push(card);
                Ok(true)
            }
            Inbound::Account { trans, fields } => {
                if self.trans != Some(trans) || self.have_account {
                    return Ok(false);
                }
                self.territory = fields.territory;
                self.billing = fields.billing;
                self.features = fields.features;
                self.have_account = true;
                Ok(true)
            }
            // A logged block refuses as the live session does.
            Inbound::Blocked {
                trans,
                value,
                reason,
                error,
            } if self.trans == Some(trans) && error != NET_SUCCESS => {
                Err(SessionError::LoginBlocked {
                    error,
                    value,
                    reason,
                })
            }
            Inbound::Complete { trans, error } => {
                if self.trans != Some(trans) {
                    return Ok(false);
                }
                if error != NET_SUCCESS {
                    return Err(SessionError::LoginRefused { error });
                }
                // The account-level fields have exactly one source, and it is
                // the login `AtoC 17`. A transaction that completed without
                // one delivered nothing to frame the characters with, which is
                // `SessionError::AccountInfoMissing`'s whole argument.
                if !self.have_account {
                    return Err(SessionError::AccountInfoMissing);
                }
                let mut view = PregameCharacters::from_login(
                    self.territory,
                    self.billing,
                    std::mem::take(&mut self.features),
                );
                for card in self.cards.drain(..) {
                    view.push(card);
                }
                self.pregame = Some(view);
                Ok(true)
            }
            // A game-server handoff, the login's gate, the account's
            // preference blob, the friend feed, district counts and a
            // transaction's string frame no character.
            Inbound::Blocked { .. }
            | Inbound::Redirect(_)
            | Inbound::Register
            | Inbound::AccountPrefs(_)
            | Inbound::Friend(_)
            | Inbound::InstanceCounts { .. }
            | Inbound::String { .. }
            | Inbound::Whisper(_)
            | Inbound::SystemText(_)
            | Inbound::AccessKeyType(_)
            | Inbound::KeyAdded { .. }
            | Inbound::PromotionBits { .. }
            | Inbound::MotdChunk(_)
            | Inbound::EmailStatus { .. }
            | Inbound::Other => Ok(false),
        }
    }
}

// --- The log format -----------------------------------------------------

/// One logged packet: the opcode from its `P` line and the bytes of its `H`
/// lines.
struct Packet {
    opcode: u16,
    unpacked: Vec<u8>,
}

/// The direction whose packets this reads. The log also carries `CtoA`,
/// `CtoS` and `StoC`; none of them is an `AtoC` message.
const DIRECTION: &str = "AtoC";

/// Yields the log's `AtoC` packets in order.
///
/// `P <seq> <dir> <epoch_ms> <tick_ms> <opcode> <hex> <name> <len> <len_src>
/// <pack>` opens a packet and `H <off_hex> <bytes…> |<ascii>|` lines under it
/// carry its bytes. A line that does not
/// parse is skipped rather than failed on: a log's tail may be torn.
fn packets(log: &str) -> impl Iterator<Item = Packet> + '_ {
    let mut current: Option<Packet> = None;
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

/// Reads a `P` line's direction and opcode, or `None` for any other direction
/// or a line too short to be one.
fn header<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<Packet> {
    // seq, dir, epoch_ms, tick_ms, opcode.
    let _seq = fields.next()?;
    if fields.next()? != DIRECTION {
        return None;
    }
    let _epoch = fields.next()?;
    let _tick = fields.next()?;
    let opcode = fields.next()?.parse::<u16>().ok()?;
    Some(Packet {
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

// --- Unpacked struct → wire -------------------------------------------------

/// Repacks one logged struct into the wire encoding `AtoC::decode` reads.
///
/// `false` means the opcode is not one the login transaction is assembled
/// from, which is the ordinary case: ten distinct `AtoC` opcodes cross this
/// link and the pregame path wants three.
fn repack(opcode: u16, unpacked: &[u8], wire: &mut Vec<u8>) -> Result<bool, TranscriptError> {
    match opcode {
        opcode::ERROR_RESPONSE => repack_error(unpacked, wire).map(|()| true),
        opcode::CHARACTER_LIST_DATA => repack_character(unpacked, wire).map(|()| true),
        opcode::ACCOUNT_INFO => repack_account(unpacked, wire).map(|()| true),
        _ => Ok(false),
    }
}

/// `AtoC 3 ErrorResponse` — `{u32 opcode, u32 trans, u32 error}`.
fn repack_error(unpacked: &[u8], wire: &mut Vec<u8>) -> Result<(), TranscriptError> {
    let opcode = opcode::ERROR_RESPONSE;
    let (trans, error) =
        read_error(unpacked).map_err(|source| TranscriptError::Truncated { opcode, source })?;

    wire.extend_from_slice(&opcode.to_le_bytes());
    wire.extend_from_slice(&trans.to_le_bytes());
    wire.extend_from_slice(&error.to_le_bytes());
    Ok(())
}

/// The struct read behind [`repack_error`], separated so one `map_err` covers
/// every field rather than one per field.
fn read_error(unpacked: &[u8]) -> Result<(u32, u32), CursorError> {
    let mut cur = Cursor::new(unpacked);
    cur.skip(UNPACKED_OPCODE_LEN)?;
    Ok((cur.u32_le()?, cur.u32_le()?))
}

/// `AtoC 7 CharacterListData` — `{u32 opcode, u32 trans, Guid, u32 error,
/// wchar_t name[20], u16 count, u16 pad, u8 summary[64]}`, 0x88 bytes.
/// **The name is emitted up to its NUL and no further.** The slot is a fixed
/// twenty units and the bytes after the terminator are whatever the buffer
/// held; they are not passed on.
fn repack_character(unpacked: &[u8], wire: &mut Vec<u8>) -> Result<(), TranscriptError> {
    let opcode = opcode::CHARACTER_LIST_DATA;
    let record =
        read_character(unpacked).map_err(|source| TranscriptError::Truncated { opcode, source })?;

    let summary = record
        .summary
        .get(..record.count)
        .ok_or(TranscriptError::ArrayOverSlot {
            opcode,
            count: record.count,
            slot: SUMMARY_SLOT_BYTES,
        })?;
    let units = record
        .name
        .as_chunks::<2>()
        .0
        .iter()
        .take_while(|pair| **pair != [0, 0])
        .count();

    wire.extend_from_slice(&opcode.to_le_bytes());
    wire.extend_from_slice(&record.trans.to_le_bytes());
    wire.extend_from_slice(&record.guid);
    wire.extend_from_slice(&record.error.to_le_bytes());
    push_wstr(wire, record.name, units);
    push_array(wire, summary);
    Ok(())
}

/// `AtoC 7`'s struct, read in field order.
struct CharacterStruct<'a> {
    trans: u32,
    guid: [u8; Guid::LEN],
    error: u32,
    /// The whole twenty-unit slot, terminator and residue included. The caller
    /// is what stops at the NUL; see [`repack_character`].
    name: &'a [u8],
    /// The `+0x44` count, in bytes.
    count: usize,
    /// The whole sixty-four-byte slot.
    summary: &'a [u8],
}

fn read_character(unpacked: &[u8]) -> Result<CharacterStruct<'_>, CursorError> {
    let mut cur = Cursor::new(unpacked);
    cur.skip(UNPACKED_OPCODE_LEN)?;
    let trans = cur.u32_le()?;
    let guid = cur.array::<{ Guid::LEN }>()?;
    let error = cur.u32_le()?;
    let name = cur.take(NAME_SLOT_UNITS.saturating_mul(2))?;
    let count = usize::from(cur.u16_le()?);
    cur.skip(ARRAY_COUNT_PADDING)?;
    let summary = cur.take(SUMMARY_SLOT_BYTES)?;
    Ok(CharacterStruct {
        trans,
        guid,
        error,
        name,
        count,
        summary,
    })
}

/// `AtoC 17 AccountInfo` — the `+0x..` offsets on `AccountInfo`'s own fields,
/// 0x118 bytes.
///
/// **The logged struct is four bytes short of that.** The field is unnamed, nothing
/// downstream reads it, and the wire encoding needs four bytes there — so a missing
/// tail is supplied as zero at this one site rather than by padding every struct,
/// which would hide a genuine truncation.
fn repack_account(unpacked: &[u8], wire: &mut Vec<u8>) -> Result<(), TranscriptError> {
    let opcode = opcode::ACCOUNT_INFO;
    let info =
        read_account(unpacked).map_err(|source| TranscriptError::Truncated { opcode, source })?;

    let features = info
        .features
        .get(..info.count)
        .ok_or(TranscriptError::ArrayOverSlot {
            opcode,
            count: info.count,
            slot: FEATURES_SLOT_BYTES,
        })?;

    wire.extend_from_slice(&opcode.to_le_bytes());
    wire.extend_from_slice(&info.trans.to_le_bytes());
    wire.extend_from_slice(&info.territory.to_le_bytes());
    wire.extend_from_slice(&info.unnamed_0c.to_le_bytes());
    for word in info.unnamed_pair {
        wire.extend_from_slice(&word.to_le_bytes());
    }
    wire.extend_from_slice(&info.account_guid);
    wire.extend_from_slice(&info.character_guid);
    wire.extend_from_slice(&info.billing.to_le_bytes());
    push_array(wire, features);
    wire.push(info.slot_110);
    // `unnamed_114`. See this function's docs.
    wire.extend_from_slice(&0u32.to_le_bytes());
    Ok(())
}

/// `AtoC 17`'s struct, read in field order.
struct AccountStruct<'a> {
    trans: u32,
    territory: u32,
    unnamed_0c: u32,
    /// `AccountInfo`'s `+0x10` and `+0x18`, in that order. A pair by that
    /// type's own docs, and unnamed on purpose: they read as an account-rights
    /// bitmask (assumed), so nothing here names them.
    unnamed_pair: [u64; 2],
    account_guid: [u8; Guid::LEN],
    character_guid: [u8; Guid::LEN],
    billing: u32,
    /// The `+0x44` count, in bytes.
    count: usize,
    /// The whole two-hundred-byte slot.
    features: &'a [u8],
    /// `+0x110`'s low byte. The slot is four bytes wide in the struct and a
    /// bare `u8` on the wire — `read_u8_slot` reads one byte — so the three
    /// high bytes are stepped over rather than carried.
    slot_110: u8,
}

fn read_account(unpacked: &[u8]) -> Result<AccountStruct<'_>, CursorError> {
    let mut cur = Cursor::new(unpacked);
    cur.skip(UNPACKED_OPCODE_LEN)?;
    let trans = cur.u32_le()?;
    let territory = cur.u32_le()?;
    let unnamed_0c = cur.u32_le()?;
    // `AccountInfo`'s `+0x10` and `+0x18`, read as the pair that type's own
    // docs call them: *"Paired with `unnamed_18` and with the feature array"*.
    // One binding rather than two named for their sameness -- neither half has
    // a meaning the other lacks, so a name distinguishing them would be
    // inventing one.
    let unnamed_pair = [cur.u64_le()?, cur.u64_le()?];
    let account_guid = cur.array::<{ Guid::LEN }>()?;
    let character_guid = cur.array::<{ Guid::LEN }>()?;
    let billing = cur.u32_le()?;
    let count = usize::from(cur.u16_le()?);
    cur.skip(ARRAY_COUNT_PADDING)?;
    let features = cur.take(FEATURES_SLOT_BYTES)?;
    let slot_110 = cur.u8()?;
    Ok(AccountStruct {
        trans,
        territory,
        unnamed_0c,
        unnamed_pair,
        account_guid,
        character_guid,
        billing,
        count,
        features,
        slot_110,
    })
}

/// Writes a `wstr[bound]`: a `u16` unit count then that many UTF-16LE units.
///
/// `units` is a count of units already established to be within `name`, so the
/// slice cannot fail; a slot longer than `u16::MAX` units does not exist in any
/// struct here and would be reported by the decoder's own bound check.
fn push_wstr(wire: &mut Vec<u8>, name: &[u8], units: usize) {
    let count = u16::try_from(units).unwrap_or(u16::MAX);
    wire.extend_from_slice(&count.to_le_bytes());
    wire.extend_from_slice(name.get(..units.saturating_mul(2)).unwrap_or(&[]));
}

/// Writes an `arr(reserve)`: a `u16` count of **bytes** then those bytes.
fn push_array(wire: &mut Vec<u8>, bytes: &[u8]) {
    let count = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    wire.extend_from_slice(&count.to_le_bytes());
    wire.extend_from_slice(bytes);
}

#[cfg(test)]
pub(crate) mod tests;
