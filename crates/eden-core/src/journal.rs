//! The live journal's line: one game or auth message, by its protocol
//! metadata only.
//!
//! `EDEN_LIVE_JOURNAL` (the composition root opens the file) appends one
//! [`JournalEntry`] per message in both directions. **No payload byte, no
//! name, no id, no token** reaches it: the link, the direction, the opcode,
//! the wire length and what Eden did with the message — all logging
//! band B (protocol integers and Eden's own diagnostic words). The one
//! payload word allowed is a protocol enum the link names
//! ([`JournalEntry::value`]: `486`'s party warning). The type has
//! no field that could hold anything else, which is the point of building
//! the line from a closed set rather than from a message's `Debug`.
//!
//! **One exception, a closed opcode set.** For the item, inventory
//! and attribute messages [`payload_limit`] names (no name, chat or account
//! field among them; `352`–`354` cut before their item-name field), the link
//! may attach the message's bytes ([`JournalEntry::payload`], at most
//! [`JOURNAL_PAYLOAD_MAX`]): item ids, bags, slots, ranks, so a live equip
//! can be replayed offline. Every other opcode, and the whole auth link,
//! stays metadata-only.
//!
//! Eden-original; no reference-project provenance.

use core::fmt;
use std::sync::Arc;

/// Which link carried the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalLink {
    /// The account (auth) server: `AtoC` in, `CtoA` out.
    Auth,
    /// The game server: `StoC` in, `CtoS` out.
    Game,
}

/// The message's direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalDirection {
    /// Server to client.
    In,
    /// Client to server.
    Out,
}

/// What Eden did with the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalHandling {
    /// Decoded into a typed message and passed to a consumer (a feed, the
    /// session's sequencing, the account machine).
    Handled,
    /// Decoded into a typed message that nothing consumes yet.
    Typed,
    /// Decoded by the wire codec only: no typed reading exists.
    Untyped,
    /// Composed and sent by Eden.
    Sent,
    /// Dropped by the Packet Logger's block list (a `StoC`
    /// before Eden's feeds, a `CtoS` before the cipher; never sent).
    Blocked,
}

/// One journal line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalEntry {
    /// The link.
    pub link: JournalLink,
    /// The direction.
    pub direction: JournalDirection,
    /// The wire opcode, the provenance bit cleared.
    pub opcode: u16,
    /// The message's plaintext length on the wire, opcode included.
    pub len: usize,
    /// What Eden did with it.
    pub handling: JournalHandling,
    /// One protocol enum word the link names for this opcode (band B):
    /// `StoC 486`'s party warning. `None` for every other message.
    pub value: Option<u32>,
    /// The message's bytes (opcode included) for an opcode
    /// [`payload_limit`] allows; `None` for every other message.
    pub payload: Option<JournalPayload>,
}

/// The most payload bytes one line carries; a longer message is cut.
pub const JOURNAL_PAYLOAD_MAX: usize = 128;

/// `352 ReportDetailHigh`'s bytes before its item name: opcode, item and two
/// more words.
const DETAIL_HIGH_PREFIX: usize = 14;
/// `353` / `354`'s bytes before the name: opcode, `350`'s nine fields (23
/// bytes) and two more words.
const DETAIL_ALL_PREFIX: usize = 33;

/// How many of a message's bytes the journal may keep, when it may keep
/// any: the closed set of item / inventory / attribute opcodes on the game
/// link. `StoC`: `54`–`59` (attributes), `110` / `111` (a character's
/// equipment: item ids by slot), `318`, `319`, `324`–`328`, `331`,
/// `333`, `334`, `338`, `339` (the inventory and the weapon sets),
/// `350`–`354` (item details; `352`–`354` only up to their name). `CtoS`:
/// `14` / `15` (attribute changes), `48` (equip), `79` (unequip). `None` for
/// every other message and for the auth link.
#[must_use]
pub const fn payload_limit(
    link: JournalLink,
    direction: JournalDirection,
    opcode: u16,
) -> Option<usize> {
    match (link, direction, opcode) {
        (JournalLink::Game, JournalDirection::In, 352) => Some(DETAIL_HIGH_PREFIX),
        (JournalLink::Game, JournalDirection::In, 353 | 354) => Some(DETAIL_ALL_PREFIX),
        (
            JournalLink::Game,
            JournalDirection::In,
            54..=59 | 110 | 111 | 318 | 319 | 324..=328 | 331 | 333 | 334 | 338 | 339 | 350 | 351,
        )
        | (JournalLink::Game, JournalDirection::Out, 14 | 15 | 48 | 79) => {
            Some(JOURNAL_PAYLOAD_MAX)
        }
        _ => None,
    }
}

/// A message's leading bytes, kept inline (the entry stays `Copy`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct JournalPayload {
    bytes: [u8; JOURNAL_PAYLOAD_MAX],
    len: u8,
    /// The message was longer than what is kept.
    cut: bool,
}

impl JournalPayload {
    /// `wire`'s first `limit` bytes (at most [`JOURNAL_PAYLOAD_MAX`]).
    #[must_use]
    pub fn new(wire: &[u8], limit: usize) -> Self {
        let keep = wire.len().min(limit).min(JOURNAL_PAYLOAD_MAX);
        let mut bytes = [0; JOURNAL_PAYLOAD_MAX];
        for (dst, src) in bytes.iter_mut().zip(wire.iter().take(keep)) {
            *dst = *src;
        }
        Self {
            bytes,
            len: u8::try_from(keep).unwrap_or(u8::MAX),
            cut: keep < wire.len(),
        }
    }

    /// `wire` for the message `link` / `direction` / `opcode`, if
    /// [`payload_limit`] allows one.
    #[must_use]
    pub fn for_message(
        link: JournalLink,
        direction: JournalDirection,
        opcode: u16,
        wire: &[u8],
    ) -> Option<Self> {
        payload_limit(link, direction, opcode).map(|limit| Self::new(wire, limit))
    }

    /// The kept bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or_default()
    }

    /// Whether the message was longer.
    #[must_use]
    pub const fn is_cut(&self) -> bool {
        self.cut
    }
}

impl fmt::Debug for JournalPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JournalPayload({self})")
    }
}

impl fmt::Display for JournalPayload {
    /// Lower-case hex, no separators; a trailing `+` when cut.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.bytes() {
            write!(f, "{b:02x}")?;
        }
        if self.cut {
            f.write_str("+")?;
        }
        Ok(())
    }
}

impl JournalLink {
    const fn word(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Game => "game",
        }
    }
}

impl JournalDirection {
    const fn word(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
        }
    }
}

impl JournalHandling {
    const fn word(self) -> &'static str {
        match self {
            Self::Handled => "handled",
            Self::Typed => "typed",
            Self::Untyped => "untyped",
            Self::Sent => "sent",
            Self::Blocked => "blocked",
        }
    }
}

impl JournalEntry {
    /// The protocol's name for the message family: `StoC`/`CtoS` on the game
    /// link, `AtoC`/`CtoA` on the auth link.
    #[must_use]
    pub const fn family(&self) -> &'static str {
        match (self.link, self.direction) {
            (JournalLink::Game, JournalDirection::In) => "StoC",
            (JournalLink::Game, JournalDirection::Out) => "CtoS",
            (JournalLink::Auth, JournalDirection::In) => "AtoC",
            (JournalLink::Auth, JournalDirection::Out) => "CtoA",
        }
    }
}

impl fmt::Display for JournalEntry {
    /// `game in StoC 405 len=48 handled` — the time is the writer's; a
    /// named value follows as ` value=N`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {} {} len={} {}",
            self.link.word(),
            self.direction.word(),
            self.family(),
            self.opcode,
            self.len,
            self.handling.word()
        )?;
        if let Some(value) = self.value {
            write!(f, " value={value}")?;
        }
        match &self.payload {
            Some(payload) => write!(f, " hex={payload}"),
            None => Ok(()),
        }
    }
}

/// Where a link hands its entries: the composition root's writer.
pub type JournalSink = Arc<dyn Fn(JournalEntry) + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::{JournalDirection, JournalEntry, JournalHandling, JournalLink};

    /// The line is the link, the direction, the family, the opcode, the
    /// length and the handling word — nothing else.
    #[test]
    fn a_line_carries_metadata_only() {
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::In,
            opcode: 405,
            len: 48,
            handling: JournalHandling::Handled,
            value: None,
            payload: None,
        };
        assert_eq!(entry.to_string(), "game in StoC 405 len=48 handled");
        let entry = JournalEntry {
            link: JournalLink::Auth,
            direction: JournalDirection::Out,
            opcode: 10,
            len: 26,
            handling: JournalHandling::Sent,
            value: None,
            payload: None,
        };
        assert_eq!(entry.to_string(), "auth out CtoA 10 len=26 sent");
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::In,
            opcode: 7,
            len: 2,
            handling: JournalHandling::Untyped,
            value: None,
            payload: None,
        };
        assert_eq!(entry.to_string(), "game in StoC 7 len=2 untyped");
    }

    /// `486`'s party warning follows the handling word.
    #[test]
    fn a_named_value_follows_the_line() {
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::In,
            opcode: 486,
            len: 3,
            handling: JournalHandling::Handled,
            value: Some(2),
            payload: None,
        };
        assert_eq!(entry.to_string(), "game in StoC 486 len=3 handled value=2");
    }

    /// An allowed opcode's bytes follow as hex; `352`–`354` stop before the
    /// item name (`+` marks the cut); a chat, an auth or an unlisted message
    /// gets none. Fails on a payload for `93` / `314` or the auth link, or a
    /// `353` keeping its name bytes.
    #[test]
    fn the_item_messages_carry_their_bytes_and_nothing_else_does() {
        use super::{JournalPayload, payload_limit};
        let game_in = |opcode| payload_limit(JournalLink::Game, JournalDirection::In, opcode);
        let swap = [0x52, 0x01, 0x01, 0x00, 0x37, 0, 0, 0, 0x38, 0, 0, 0];
        let entry = JournalEntry {
            link: JournalLink::Game,
            direction: JournalDirection::In,
            opcode: 338,
            len: swap.len(),
            handling: JournalHandling::Handled,
            value: None,
            payload: JournalPayload::for_message(
                JournalLink::Game,
                JournalDirection::In,
                338,
                &swap,
            ),
        };
        assert_eq!(
            entry.to_string(),
            "game in StoC 338 len=12 handled hex=520101003700000038000000"
        );
        let all = [0xab; 421];
        let cut = JournalPayload::for_message(JournalLink::Game, JournalDirection::In, 353, &all)
            .expect("353 allowed");
        assert_eq!((cut.bytes().len(), cut.is_cut()), (33, true));
        assert!(cut.to_string().ends_with('+'));
        assert_eq!(game_in(352), Some(14));
        // A character's nine slots, whole.
        let equip = [0xab; 42];
        let whole =
            JournalPayload::for_message(JournalLink::Game, JournalDirection::In, 110, &equip)
                .expect("110 allowed");
        assert_eq!((whole.bytes().len(), whole.is_cut()), (42, false));
        assert!(game_in(111).is_some_and(|limit| limit >= 14));
        for opcode in [93, 94, 314, 0, 405] {
            assert_eq!(game_in(opcode), None, "StoC {opcode}");
        }
        assert_eq!(
            payload_limit(JournalLink::Auth, JournalDirection::In, 338),
            None
        );
        assert_eq!(
            payload_limit(JournalLink::Game, JournalDirection::Out, 62),
            None
        );
        assert!(payload_limit(JournalLink::Game, JournalDirection::Out, 48).is_some());
    }
}
