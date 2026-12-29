//! A character's summary as received, written again with what the game holds
//! now: the bytes `CtoA 9` sends back.
//!
//! The client builds the record from the player it draws and leaves some bytes
//! unwritten (`+0x1e` bits 2 to 7, `+0x1f`, `+0x21..0x25`: what its memory
//! held). [`SummaryRecord::rewritten`] starts from the received record
//! instead: every byte it does not set keeps its value. The home campaign and
//! the `PvP` bit are the character's for life and are kept too.
//!
//! # The three binary-parsing questions
//!
//! 1. **Minimum valid input: `0x25` bytes**, a version-8 record without a
//!    piece; any other is no record ([`SummaryRecord::received`] is `None`).
//! 2. **Maximum induced allocation: [`V8_LEN`] bytes** a record.
//! 3. **Truncation, unknown version, invalid offset:** no record. The length
//!    must be exactly that of the declared pieces. An older version is not
//!    upgraded here: its record stays as the server has it.

use std::fmt;

use super::{
    APPEARANCE_AT, BETA_MODE_BITS, CharacterSummary, DHUUM, FLAGS_AT, GUILD_AT, Guid, HELM,
    MODES_AT, PIECE_COUNT_AT, PIECE_LEN, PIECE_SLOTS, PIECES_AT, PieceDye, VERSION,
};

/// `+0x02`: the last outpost.
const OUTPOST_AT: usize = 0x02;
/// `+0x04`: the start token.
const TOKEN_AT: usize = 0x04;
/// The level's place and width in the flags word.
const LEVEL: (u16, u16) = (4, 0x1F);
/// The secondary profession's.
const SECONDARY: (u16, u16) = (10, 0xF);

/// One received version-8 summary, whole. Its `Debug` prints the length only:
/// the bytes are an account's fingerprint. Kept in memory, never written out.
#[derive(Clone, PartialEq, Eq)]
pub struct SummaryRecord(Vec<u8>);

impl fmt::Debug for SummaryRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SummaryRecord({} bytes)", self.0.len())
    }
}

/// The outpost a character was last in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LivePlace {
    /// Its map id.
    pub outpost: u16,
    /// The start token its instance told; `None`: none seen, the record's
    /// stays.
    pub start_token: Option<u32>,
    /// The guild whose hall it is, when it is the character's own.
    pub guild_hall: Option<Guid>,
}

/// One worn armor piece: its composite item id and its dye.
pub type LivePiece = (u16, PieceDye);

/// What the game holds of a character now.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent wire flag bits")]
pub struct LiveSummary<'a> {
    /// The place; `None` in a mission or an explorable area, where the
    /// record's stays.
    pub place: Option<LivePlace>,
    /// The packed appearance word.
    pub appearance_word: u32,
    /// The level.
    pub level: u8,
    /// The secondary profession.
    pub secondary_profession: u8,
    /// The headgear is shown.
    pub helm_shown: bool,
    /// Dhuum's Covenant.
    pub dhuums_covenant: bool,
    /// Reforged Mode.
    pub reforged: bool,
    /// Melandru's Accord.
    pub melandrus_accord: bool,
    /// The worn armor, in the record's order.
    pub pieces: &'a [LivePiece],
}

/// Why a record is not written again: the state cannot be this character's
/// whole state, so the record stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotWritten {
    /// The appearance's primary profession is another one.
    #[error("another primary profession")]
    Profession,
    /// The level is below the record's, or past its five bits.
    #[error("the level went back or does not fit")]
    Level,
    /// No armor where the record has some, more than five pieces, or a piece
    /// with no id.
    #[error("the armor is not whole")]
    Pieces,
}

impl SummaryRecord {
    /// The record in `bytes`, `None` unless it is a version-8 one of exactly
    /// its pieces' length.
    #[must_use]
    pub fn received(bytes: &[u8]) -> Option<Self> {
        let version = bytes.first_chunk::<2>().map(|v| u16::from_le_bytes(*v))?;
        let count = usize::from(*bytes.get(PIECE_COUNT_AT)?);
        let whole = count <= PIECE_SLOTS && bytes.len() == piece_at(count);
        (version == VERSION && whole).then(|| Self(bytes.to_vec()))
    }

    /// The bytes, for `CtoA 9`.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The record with `live` in it, `None` when nothing the client compares
    /// differs: the headgear switch alone is no difference, it goes along with
    /// the next one.
    ///
    /// # Errors
    ///
    /// [`NotWritten`] when `live` cannot be this character's whole state.
    pub fn rewritten(&self, live: &LiveSummary<'_>) -> Result<Option<Self>, NotWritten> {
        let Ok(old) = CharacterSummary::parse(&self.0) else {
            return Ok(None);
        };
        if (live.appearance_word >> 20) & 0xF != u32::from(old.primary_profession) {
            return Err(NotWritten::Profession);
        }
        if live.level < old.level || u16::from(live.level) > LEVEL.1 {
            return Err(NotWritten::Level);
        }
        let ids = live.pieces.iter().all(|(id, _)| *id != 0);
        let lost = live.pieces.is_empty() && old.piece_count != 0;
        if !ids || lost || live.pieces.len() > PIECE_SLOTS {
            return Err(NotWritten::Pieces);
        }
        let mut out = self.0.clone();
        out.resize(piece_at(live.pieces.len()), 0);
        if let Some(place) = live.place {
            put(&mut out, OUTPOST_AT, &place.outpost.to_le_bytes());
            if let Some(token) = place.start_token {
                put(&mut out, TOKEN_AT, &token.to_le_bytes());
            }
            let guild = place.guild_hall.map_or([0; 16], |guild| *guild.as_bytes());
            put(&mut out, GUILD_AT, &guild);
        }
        put(&mut out, APPEARANCE_AT, &live.appearance_word.to_le_bytes());
        let field = |(at, mask): (u16, u16), value: u8| (u16::from(value) & mask) << at;
        let kept = !(LEVEL.1 << LEVEL.0 | SECONDARY.1 << SECONDARY.0 | HELM | DHUUM);
        let mut flags = word(&out, FLAGS_AT) & kept;
        flags |= field(LEVEL, live.level) | field(SECONDARY, live.secondary_profession);
        flags |= if live.dhuums_covenant { DHUUM } else { 0 };
        let helm = |on: bool| if on { HELM } else { 0 };
        // Compared with the record's own switch, written with the live one.
        put(
            &mut out,
            FLAGS_AT,
            &(flags | helm(old.helm_shown)).to_le_bytes(),
        );
        let modes = u8::from(live.reforged) | u8::from(live.melandrus_accord) << 1;
        let stale = out.get(MODES_AT).copied().unwrap_or(0) & !BETA_MODE_BITS;
        put(&mut out, MODES_AT, &[stale | modes]);
        let count = u8::try_from(live.pieces.len()).unwrap_or(0);
        put(&mut out, PIECE_COUNT_AT, &[count]);
        for (i, (id, dye)) in live.pieces.iter().enumerate() {
            let ([a, b], [c, d]) = (id.to_le_bytes(), dye.color.to_le_bytes());
            let piece = [a, b, c, d, dye.material];
            put(&mut out, piece_at(i), &piece);
        }
        if out == self.0 {
            return Ok(None);
        }
        put(
            &mut out,
            FLAGS_AT,
            &(flags | helm(live.helm_shown)).to_le_bytes(),
        );
        Ok(Some(Self(out)))
    }
}

/// Where piece `index` stands: with the count of the pieces, the length.
const fn piece_at(index: usize) -> usize {
    PIECES_AT.saturating_add(index.saturating_mul(PIECE_LEN))
}

/// The little-endian word at `at`, 0 past the end.
fn word(bytes: &[u8], at: usize) -> u16 {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk::<2>)
        .map_or(0, |b| u16::from_le_bytes(*b))
}

/// `value` at `at`, when it fits.
fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    if let Some(slot) = bytes.get_mut(at..).and_then(|b| b.get_mut(..value.len())) {
        slot.copy_from_slice(value);
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
