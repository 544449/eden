//! The character summary carried inside `AtoC 7` — decoded into named
//! fields, with the undecodable parts left behind.
//!
//! This module decodes the client's summary as **version 8** (older ones are
//! upgraded first). The two professions are assumed, as their fields say.
//!
//! # 62 or 64? Both, and they are different quantities
//!
//! | Number | What it is |
//! |---|---|
//! | **64** | the *wire reserve*, an upper bound on the byte array `AtoC 7` and `CtoA 9` carry |
//! | **62** | `V8_LEN` — the *size of the version-8 struct*, which is what actually gets sent |
//!
//! So the message layer's [`SUMMARY_RESERVE`](super::atoc) is 64 because a
//! reserve is what the descriptor declares, and this module's [`V8_LEN`] is
//! 62 because a struct is what the bytes are. A character wearing fewer than
//! five pieces is sent with only those: `0x25 + 5 · pieceCount` bytes (57 for
//! four), read with the missing slots empty. Shorter than that, or longer
//! than 62, is rejected — the two extra bytes the reserve allows are not part
//! of any layout this module knows.
//!
//! The version-8 layout:
//!
//! ```text
//! +0x00  u16   version
//! +0x02  u16   lastOutpost
//! +0x04  u32   lastTimePlayed        (not surfaced)
//! +0x08  u32   packed appearance     (surfaced whole; bits 20..23 also named)
//! +0x0c  u8[16] guildHallGuid        (kept, redacted)
//! +0x1c  u16   campaign / level / isPvP / secondaryProfession / helmStatus / Dhuum
//! +0x1e  u8    bits 0-1: Reforged / Melandru; bits 2-7 padding (never surfaced)
//! +0x1f  u8    padding               (never surfaced -- see below)
//! +0x20  u8    pieceCount
//! +0x21  u8[4] padding               (never surfaced -- see below)
//! +0x25  5 x 5 pieces[5]             {u16 compositeId, u16 color, u8 material}
//! =0x3e  62
//! ```
//!
//! The `pieces[]` element is decoded whole: each slot is a `u16`, a `u16` and a
//! `u8`, so the boundary after the colour is at `+0x04`. See [`PieceDye`], which
//! also records why GWCA's `DyeInfo` is not this layout.
//!
//! # Padding is not merely uninteresting; it is other people's memory
//!
//! The two padding regions are **genuine uninitialised client heap**, which
//! the real client sends to the server verbatim. The byte at `+0x1e` holds two
//! beta-mode bits (Reforged in bit 0, Melandru in bit 1); only those two are
//! read.
//!
//! This module does not read those bytes into any field, so they cannot
//! reach a log, an error string or a surface. That is the property that
//! makes [`CharacterSummary`]'s derived `Debug` safe: every field on it is
//! **safe to log** (profession, campaign, level and outpost ids, the appearance
//! word, the worn item ids and each piece's dye), except the guild GUID: stored as
//! a [`Guid`], whose `Debug` redacts, and never logged. The one thing it
//! deliberately does **not** carry is the raw blob.
//!
//! Every test buffer is built from the field table above: the blob is an
//! account fingerprint and contains that uninitialised memory.
//!
//! # The three binary-parsing questions
//!
//! 1. **Minimum valid input: 62 bytes for version 8**, which is also its
//!    maximum — the layout is fixed. An older record (3–7)
//!    needs its pieces and no more: `0x25` bytes with no piece, plus four
//!    (3–5) or five (6, 7) per piece, at most 64. Below 2 bytes there is not
//!    even a version word and the answer is [`CharacterSummaryError::Cursor`];
//!    from 2 bytes up, an unrecognised version is answered before the length
//!    is looked at, so a short version-2 blob reports the version rather
//!    than the length. Two lengths come before all of
//!    that, as in the client — **8 bytes**
//!    (the leading `u32` is the appearance word, nothing else is read) and
//!    **one zero byte** (appearance 0) both decode, so the true minimum is
//!    1 byte.
//!
//! 2. **Maximum induced allocation: none.** [`CharacterSummary`] is a fixed
//!    `Copy` value with no owned field, and [`CharacterSummary::parse`]
//!    borrows its input. There is no count on this wire to size anything
//!    from, which is the whole reason the reserve exists one layer up. An
//!    older record is upgraded in fixed 64-byte stack arrays (one per
//!    filter step, five at most); the piece count only ever bounds a loop
//!    that is also capped at five.
//!
//! 3. **Truncation, unknown version, invalid offset.** Truncation and
//!    over-length are both [`CharacterSummaryError::BadLength`] — unlike the
//!    message layer, "need more bytes" is not a state here, because the
//!    caller is handed a complete array by [`super::atoc`] and a short one
//!    is malformed rather than pending. An unknown version is
//!    [`CharacterSummaryError::UnknownVersion`] and stops the decode.
//!    Versions 3–7 are brought to 8 as
//!    the client does (see the private `upgrade`); 0–2 and 9 up are refused, as
//!    the client refuses them. There are no offsets in this format — every field is at
//!    a fixed position per version.
//!
//! # The flags word
//!
//! Source: the field names (campaign, level, `PvP`, secondary profession) are
//! Headquarter's `code/client/character.h` (MIT, `NOTICE`), labels only; see also
//! GWCA's `PreGameContext.h` accessors (nothing taken). The `pieces[]` element
//! differs from GWCA's `DyeInfo` — see [`PieceDye`].
//!
//! The meanings of the fields are labels, and the professions are assumed.
//!
//! ## Where GWCA differs, and Eden must not follow
//!
//! **GWCA masks `level` with `0x3F` (6 bits); Headquarter declares 5.** The
//! sixth bit is `isPvP`, so `GWCA::GetLevel()` returns
//! `level | (isPvP << 5)` and reports a level-20 `PvP` character as **level
//! 52**. Five bits is right.
//!
//! [`CharacterSummary::parse`] uses 5 bits, and
//! `a_pvp_character_is_not_level_52` is the regression test.

use eden_core::{Cursor, CursorError};

use super::types::Guid;

mod record;

pub use record::{LivePiece, LivePlace, LiveSummary, NotWritten, SummaryRecord};

/// The only summary layout this module decodes.
///
/// **8, not 6.** Headquarter's `character.h:15` comment (*"currently it's
/// always 6"*) is stale. The client upgrades a version-6 record to this layout,
/// and so does [`CharacterSummary::parse`].
pub const VERSION: u16 = 8;

/// The offset of the packed appearance word.
const APPEARANCE_AT: usize = 0x08;
/// The guild GUID, sixteen bytes.
const GUILD_AT: usize = 0x0c;
/// The offset of the flags word.
const FLAGS_AT: usize = 0x1c;
/// The beta-mode byte after it.
const MODES_AT: usize = 0x1e;
/// The piece count.
const PIECE_COUNT_AT: usize = 0x20;
/// The first piece; each is [`PIECE_LEN`] bytes.
const PIECES_AT: usize = 0x25;
/// A version-3 record's guild GUID, four bytes later than
/// in every later version.
const V3_GUILD_AT: usize = 0x10;
/// A version-3 record's first piece, four bytes earlier (`+0x21`).
const V3_PIECES_AT: usize = 0x21;
/// The width of a piece before version 6: `{u16 compositeId, u16 color}`,
/// no material byte (the version-5 step adds it, as 0).
const OLD_PIECE_LEN: usize = 4;
/// Flags bit 14, the helm.
const HELM: u16 = 1 << 14;
/// Flags bit 15, Dhuum's Covenant.
const DHUUM: u16 = 1 << 15;
/// The wire reserve (`atoc`'s 64), and the size of a record between two
/// filter steps.
const RESERVE: usize = 64;

/// One record between two filter steps — its bytes, zero
/// past its end.
type Record = [u8; RESERVE];

/// Entry `n` takes version `n + 3` to `n + 4`.
const STEPS: [fn(&Record) -> Record; 5] = [version3, version4, version5, version6, version7];

/// An older summary brought to version 8 as the client does.
///
/// A version below 8 goes through one step per version until it reaches 8.
/// There is none for 0, 1 and 2: `None` here, and
/// [`CharacterSummary::parse`] refuses them. `None` for 8 too (nothing to do).
///
/// What each step does is on [`version3`] … [`version7`]. A bit a step does not
/// set is 0.
///
/// # Errors
///
/// [`CharacterSummaryError::BadLength`] for a record declaring more than
/// five pieces (the version-3 filter fails it, and for 4–7 the import's
/// `pieceCount < 6` does), longer than the 64-byte reserve, or shorter than
/// its pieces. **The last is Eden's, not the client's** for 4–7: the client
/// checks that length for version 3 only. Eden refuses rather than invent the
/// missing bytes.
fn upgrade(version: u16, bytes: &[u8]) -> Result<Option<[u8; V8_LEN]>, CharacterSummaryError> {
    /// The oldest version with a filter.
    const OLDEST: u16 = 3;
    if !(OLDEST..VERSION).contains(&version) {
        return Ok(None);
    }
    let bad = || CharacterSummaryError::BadLength { len: bytes.len() };
    let count = usize::from(*bytes.get(PIECE_COUNT_AT).ok_or_else(bad)?);
    let (first, width) = match version {
        OLDEST => (V3_PIECES_AT, OLD_PIECE_LEN),
        4 | 5 => (PIECES_AT, OLD_PIECE_LEN),
        _ => (PIECES_AT, PIECE_LEN),
    };
    let used = count
        .saturating_mul(width)
        .saturating_add(first)
        .max(PIECES_AT);
    if count > PIECE_SLOTS || bytes.len() < used || bytes.len() > RESERVE {
        return Err(bad());
    }
    let mut record: Record = [0; RESERVE];
    for (to, from) in record.iter_mut().zip(bytes) {
        *to = *from;
    }
    for step in STEPS
        .iter()
        .skip(usize::from(version.saturating_sub(OLDEST)))
    {
        record = step(&record);
    }
    let mut out = [0u8; V8_LEN];
    out.copy_from_slice(&record[..V8_LEN]);
    Ok(Some(out))
}

/// A version-8 record that carries only the pieces it declares (the server
/// sends `0x25 + 5 · pieceCount` bytes for a character wearing fewer than
/// five), as the full 62-byte record: the missing slots empty.
///
/// # Errors
///
/// [`CharacterSummaryError::BadLength`] when the record is shorter than its
/// header or its declared pieces, or declares more than five.
fn short_v8(bytes: &[u8]) -> Result<[u8; V8_LEN], CharacterSummaryError> {
    let bad = || CharacterSummaryError::BadLength { len: bytes.len() };
    let count = usize::from(*bytes.get(PIECE_COUNT_AT).ok_or_else(bad)?);
    let used = count.saturating_mul(PIECE_LEN).saturating_add(PIECES_AT);
    if count > PIECE_SLOTS || bytes.len() < used {
        return Err(bad());
    }
    let mut out = [0u8; V8_LEN];
    for (to, from) in out.iter_mut().zip(bytes) {
        *to = *from;
    }
    Ok(out)
}

/// The flags word of a record.
fn flags_of(record: &Record) -> u16 {
    let mut word = [0; 2];
    word.copy_from_slice(&record[FLAGS_AT..MODES_AT]);
    u16::from_le_bytes(word)
}

/// Writes the flags word.
fn set_flags(record: &mut Record, flags: u16) {
    record[FLAGS_AT..MODES_AT].copy_from_slice(&flags.to_le_bytes());
}

/// A new record of `version` with what the steps from versions 4 to 7 all copy
/// to the same place: `+0x02..+0x1c` (last outpost, time played, appearance,
/// guild GUID) and `+0x20..+0x25` (the piece count and the four bytes after
/// it). Flags, `+0x1e`, `+0x1f` and the pieces are each step's own.
fn carry(record: &Record, version: u16) -> Record {
    let mut out = [0; RESERVE];
    out[..2].copy_from_slice(&version.to_le_bytes());
    out[2..FLAGS_AT].copy_from_slice(&record[2..FLAGS_AT]);
    out[PIECE_COUNT_AT..PIECES_AT].copy_from_slice(&record[PIECE_COUNT_AT..PIECES_AT]);
    out
}

/// Copies the declared pieces from `at`, `width` bytes each, to `+0x25`,
/// `out_width` each: `{u16 compositeId, u16 color}` always, the material
/// byte where both are five wide; a four-byte piece widened to five keeps
/// material 0. At most five, whatever the count says.
fn copy_pieces(record: &Record, at: usize, width: usize, out: &mut Record, out_width: usize) {
    let count = usize::from(record[PIECE_COUNT_AT]).min(PIECE_SLOTS);
    let from = record.get(at..).unwrap_or_default().chunks_exact(width);
    let to = out
        .get_mut(PIECES_AT..)
        .unwrap_or_default()
        .chunks_exact_mut(out_width);
    for (to, from) in to.zip(from).take(count) {
        for (to, from) in to.iter_mut().zip(from) {
            *to = *from;
        }
    }
}

/// Version 3 → 4.
///
/// Its checks are [`upgrade`]'s (at least `0x25` bytes, at most five
/// pieces, `0x21 + 4 · pieceCount` bytes). It copies last outpost, time
/// played and appearance in place; drops `+0x0c..+0x10`; moves the guild
/// GUID up from `+0x10` and the pieces from `+0x21` to `+0x25` (four bytes
/// each, still four); and zeroes `+0x21..+0x25`. The flags word is new: the
/// campaign is 2 (Factions) when the appearance's primary profession (bits
/// 20..23) is 7 or 8, else 1 (Prophecies); level, `PvP` and secondary
/// profession are 0. Bits 14 and 15 and `+0x1e`/`+0x1f` are 0 here; the
/// version-4 step sets bit 14.
fn version3(record: &Record) -> Record {
    /// Factions, for an Assassin (7) or a Ritualist (8).
    const FACTIONS: u16 = 2;
    /// Prophecies, for anyone else.
    const PROPHECIES: u16 = 1;
    let mut out = [0; RESERVE];
    out[..2].copy_from_slice(&4u16.to_le_bytes());
    out[2..GUILD_AT].copy_from_slice(&record[2..GUILD_AT]);
    out[GUILD_AT..FLAGS_AT].copy_from_slice(&record[V3_GUILD_AT..PIECE_COUNT_AT]);
    let mut appearance = [0; 4];
    appearance.copy_from_slice(&record[APPEARANCE_AT..GUILD_AT]);
    let profession = (u32::from_le_bytes(appearance) >> 20) & 0xF;
    let campaign = if matches!(profession, 7 | 8) {
        FACTIONS
    } else {
        PROPHECIES
    };
    set_flags(&mut out, campaign);
    out[PIECE_COUNT_AT] = record[PIECE_COUNT_AT];
    copy_pieces(record, V3_PIECES_AT, OLD_PIECE_LEN, &mut out, OLD_PIECE_LEN);
    out
}

/// Version 4 → 5: checks nothing; [`carry`]; flags bits 0..13 kept, **bit 14
/// (the helm) set**, bit 15 0; `+0x1e`, `+0x1f` not written; four-byte pieces
/// copied.
fn version4(record: &Record) -> Record {
    let mut out = carry(record, 5);
    set_flags(&mut out, (flags_of(record) & !(HELM | DHUUM)) | HELM);
    copy_pieces(record, PIECES_AT, OLD_PIECE_LEN, &mut out, OLD_PIECE_LEN);
    out
}

/// Version 5 → 6: checks nothing; [`carry`]; flags bits 0..14 kept, bit 15 0;
/// `+0x1e`, `+0x1f` not written; **each piece widened from four bytes to five,
/// material 0** — the record becomes `pieceCount · 5 + 0x25` bytes.
fn version5(record: &Record) -> Record {
    let mut out = carry(record, 6);
    set_flags(&mut out, flags_of(record) & !DHUUM);
    copy_pieces(record, PIECES_AT, OLD_PIECE_LEN, &mut out, PIECE_LEN);
    out
}

/// Version 6 → 7: checks nothing; [`carry`]; flags bits 0..14 kept, **bit 15
/// cleared**; `+0x1e` 0; pieces copied.
fn version6(record: &Record) -> Record {
    let mut out = carry(record, 7);
    set_flags(&mut out, flags_of(record) & !DHUUM);
    copy_pieces(record, PIECES_AT, PIECE_LEN, &mut out, PIECE_LEN);
    out
}

/// Version 7 → 8: checks nothing; [`carry`]; the whole flags word; `+0x1e` as
/// its bit 0 only; `+0x1f` zero; pieces copied.
fn version7(record: &Record) -> Record {
    let mut out = carry(record, VERSION);
    set_flags(&mut out, flags_of(record));
    out[MODES_AT] = record[MODES_AT] & 1;
    copy_pieces(record, PIECES_AT, PIECE_LEN, &mut out, PIECE_LEN);
    out
}

/// The exact size of a version-8 summary, in bytes.
///
/// Not the wire reserve, which is 64. See the module docs, "62 or 64?".
pub const V8_LEN: usize = 62;

/// The number of `pieces[]` slots a version-8 summary carries.
///
/// Fixed by the layout, not by the count at `+0x20`: five slots are what make
/// the struct come out at [`V8_LEN`]. [`CharacterSummary::piece_count`] says
/// how many of them are meant.
pub const PIECE_SLOTS: usize = 5;

/// The size of one `pieces[]` element: `{u16 compositeId, u16 color,
/// u8 material}`.
const PIECE_LEN: usize = 5;

/// The bits of `+0x1e` that are fields (Reforged Mode, Melandru's Accord); the
/// byte's other six are padding.
const BETA_MODE_BITS: u8 = 0x3;

/// [`CharacterSummary::parse`] reads each piece as `2 + 2 + 1` bytes, and
/// [`V8_LEN`] is only 62 if that sums to [`PIECE_LEN`]. Adding a field to the
/// element without changing this constant would break that arithmetic, so it is
/// checked at compile time.
const _: () = assert!(PIECE_LEN == 2 + 2 + 1);

/// The cosmetic half of one `pieces[]` element: `{u16 color, u8 material}` at
/// `+0x02` and `+0x04`.
///
/// Each slot is a `u16`, a `u16` and a `u8`. Field 1 is a colour word and field
/// 2 an item material.
///
/// ⚠ **This is not GWCA's `DyeInfo`, and following that struct here gets the
/// field boundaries wrong.** `DyeInfo` is `{u8 dye_tint; u8 dye1:4 dye2:4;
/// u8 dye3:4 dye4:4}` — a tint byte *first*, then four nibbles. The wire has
/// no tint byte: the four nibbles are the low half of a `u16` and the byte
/// after them is the palette row. The two layouts happen to agree on the
/// commonest case (one dye, everything else zero), which is why the
/// difference survives casual inspection.
///
/// Carried as the wire's two numbers rather than as a decoded colour: the
/// decode needs the shipped palette, which lives in `eden-assets`
/// (`eden_assets::composite::dye`), and this crate parses messages.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PieceDye {
    /// The `color` word at `+0x02`.
    ///
    /// **Two encodings, and [`material`](Self::material) says which.** When
    /// `material == 0` this is a `ColorShift` packed into 16 bits; otherwise
    /// it is up to four 4-bit item-colour dye indices, least-significant
    /// nibble first. The client takes the encoding from `material` alone, which
    /// is why no third field is needed to tell them apart.
    pub color: u16,
    /// The item material at `+0x04` — the dye palette's row, and the encoding
    /// discriminant above.
    ///
    /// Surfaced, not validated. The client requires `material < 50` and takes
    /// anything above `0x31` as `1`; neither is enforced here, because a bound
    /// the wire can violate is the decoder's business one layer on.
    pub material: u8,
}

/// A character's summary, decoded: appearance-word professions, level,
/// campaign, last outpost, and whether the character is in a guild.
///
/// One per `AtoC 7 CharacterListData`, decoded from
/// [`CharacterListData::summary`](super::atoc::CharacterListData::summary).
///
/// **Every field here is safe to log**
/// but [`guild_guid`](Self::guild_guid), whose type redacts its `Debug`
/// (stored, never logged); the fields that are not are absent by
/// construction rather than by discipline: the padding is never read, and
/// the raw blob is not retained. That is what makes the derived `Debug` safe
/// to hand to `tracing`.
///
/// It is deliberately **not** a view model. It carries the ids the wire
/// carries; turning `campaign == 2` into the word *"Factions"* needs the
/// client's constant tables and belongs to whatever renders.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent wire flag bits, public fields read by other crates"
)]
pub struct CharacterSummary {
    /// The layout version, at `+0x00`. Always [`VERSION`] — a summary that
    /// says anything else does not decode.
    ///
    /// Retained rather than dropped so a caller can log *which* layout it
    /// read without re-parsing, and so the field the version gate turns on
    /// is visible in the value it produced.
    pub version: u16,

    /// The character's last outpost, at `+0x02`.
    ///
    /// A mission id into the client's **constant mission table**,
    /// **not** an archive map-file id. The two
    /// are different namespaces and conflating them is a known mistake.
    ///
    /// The same number as `CtoA 41`'s `map_id` and `AtoC 9`'s. Left as a
    /// number.
    pub last_outpost: u16,

    /// The campaign, bits 0..3 of the `u16` at `+0x1c`.
    ///
    /// `0 = PvP`, `1 = Prophecies`, `2 = Factions`, `3 = Nightfall`. `campaign
    /// == 0` **iff** [`is_pvp`](Self::is_pvp).
    ///
    /// **The field is four bits wide and only four values are accounted
    /// for.** Values 4..=15 are reachable on the wire and mean nothing known,
    /// which is why this is a number and not an `enum` — an `enum` would be
    /// claiming the table is complete.
    pub campaign: u8,

    /// The character's level, bits 4..8 of the `u16` at `+0x1c` — **five
    /// bits**, so at most 31.
    ///
    /// ⚠ **Do not widen this to six bits.** The sixth bit is
    /// [`is_pvp`](Self::is_pvp), and GWCA's `0x3F` mask reports a level-20
    /// `PvP` character as level 52. See the module docs.
    pub level: u8,

    /// The `PvP` flag, bit 9 of the `u16` at `+0x1c`.
    ///
    /// See [`campaign`](Self::campaign).
    pub is_pvp: bool,

    /// Bit 14 of the `u16` at `+0x1c`: the character scene draws a piece of
    /// composite type 17 or 19 (the headgear) only while it is set.
    pub helm_shown: bool,

    /// Dhuum's Covenant, bit 15 of the `u16` at `+0x1c` (GWToolbox's `props[7]`
    /// bit 15).
    pub dhuums_covenant: bool,

    /// Reforged Mode, bit 0 of the byte at `+0x1e` (GWToolbox's `props[7]` bit
    /// 16).
    pub reforged: bool,

    /// Melandru's Accord, bit 1 of the byte at `+0x1e` (GWToolbox's `props[7]`
    /// bit 17).
    pub melandrus_accord: bool,

    /// Whether the guild-hall GUID at `+0x0c` is valid, i.e. whether the
    /// character's last place is its own guild's hall: the GUID is set only in
    /// that hall and not as a guest. A guild's member anywhere else has none.
    /// Play goes there.
    ///
    /// Valid means non-zero.
    pub has_guild: bool,

    /// The guild GUID at `+0x0c` (`guildHallGuid`), all zero outside the own
    /// guild's hall — [`has_guild`](Self::has_guild) is its validity.
    ///
    /// **Stored**: kept in memory, **never logged** — a [`Guid`]'s `Debug`
    /// prints `[redacted guid]`, so the derived `Debug` stays safe — and never
    /// written to disk.
    pub guild_guid: Guid,

    /// The armour-piece count, at `+0x20`.
    ///
    /// Surfaced, not interpreted. The pieces themselves **are** decoded, all
    /// five bytes — see [`pieces`](Self::pieces) and [`dyes`](Self::dyes).
    pub piece_count: u8,

    /// The packed appearance `u32` at `+0x08`, whole and undecoded.
    ///
    /// Not redacted: only the raw blob is sensitive, and it is never retained.
    ///
    /// Undecoded on purpose. It is the word
    /// `eden_assets::composite::resolve` takes, and every one of its eight
    /// slots is unpacked there against the client's appearance-slot table — so
    /// splitting it here would be a second, weaker copy of that unpack.
    /// [`primary_profession`](Self::primary_profession) is the one slot this
    /// module surfaces, because a card renders it.
    pub appearance_word: u32,

    /// The `pieces[]` composite item ids, at `+0x25`, all
    /// [`PIECE_SLOTS`] slots.
    ///
    /// **A composite item id, not a `.dat` file id.** The name `fileId` is
    /// inherited from GWCA and
    /// Headquarter and is wrong. The `.dat` ids are two hops further on, inside
    /// the item record.
    ///
    /// Use [`worn`](Self::worn) rather than this array: it is the prefix the
    /// count declares, which is what the resolver wants.
    pub pieces: [u16; PIECE_SLOTS],

    /// The `pieces[]` cosmetic fields, at `+0x02` and `+0x04` of each slot —
    /// **the armour dye**, parallel to [`pieces`](Self::pieces).
    ///
    /// See [`PieceDye`].
    ///
    /// Dye is decoded appearance data, not a correlating identifier, and it is
    /// what makes a rendered character the right colour. The raw blob is still
    /// never retained, and the two padding regions are still never read — this
    /// field is decoded from bytes the layout accounts for, not from the bytes
    /// it does not.
    ///
    /// Use [`worn_dyes`](Self::worn_dyes), which is the prefix
    /// [`piece_count`](Self::piece_count) declares.
    pub dyes: [PieceDye; PIECE_SLOTS],

    /// Assumed: the primary profession, bits 20..23 of the packed appearance
    /// `u32` at `+0x08`.
    ///
    /// A profession id (one of 11).
    /// The bit position is GWCA's and Headquarter's.
    pub primary_profession: u8,

    /// Assumed: the secondary profession, bits 10..13 of the `u16` at `+0x1c`.
    ///
    /// Assumed: `0` is *no secondary profession*.
    pub secondary_profession: u8,
}

impl CharacterSummary {
    /// Decodes a version-8 summary; versions 3 to 7 are first brought to 8
    /// as the client does (the private `upgrade`).
    ///
    /// The input is the byte array `AtoC 7` carried, exactly as
    /// [`CharacterListData::summary`](super::atoc::CharacterListData::summary)
    /// borrows it. Nothing is retained: the return value is `Copy` and the
    /// blob may be dropped immediately, which is what keeps the padding out
    /// of everything downstream.
    ///
    /// # Errors
    ///
    /// [`CharacterSummaryError::UnknownVersion`] for any version but 3 to
    /// [`VERSION`] (the client refuses 0–2 and 9 up),
    /// checked **before** the length so that an unrecognised layout is
    /// reported as one; [`CharacterSummaryError::BadLength`] for a version-8
    /// buffer longer than [`V8_LEN`] or shorter than its pieces (the private
    /// `short_v8`), or an older one shorter than its
    /// pieces, declaring more than five, or over 64 bytes;
    /// [`CharacterSummaryError::Cursor`] for a buffer too short to hold even
    /// the version word, except a single zero byte. An 8-byte buffer never
    /// fails (see the private `appearance_only`).
    pub fn parse(bytes: &[u8]) -> Result<Self, CharacterSummaryError> {
        // These two lengths are answered before any version is read, and both
        // import.
        match *bytes {
            [a, b, c, d, _, _, _, _] => {
                return Ok(Self::appearance_only(u32::from_le_bytes([a, b, c, d])));
            }
            [0] => return Ok(Self::appearance_only(0)),
            _ => {}
        }
        let version = Cursor::new(bytes).u16_le()?;
        if let Some(upgraded) = upgrade(version, bytes)? {
            return Self::parse(&upgraded);
        }
        if version == VERSION && bytes.len() < V8_LEN {
            return Self::parse_v8(&short_v8(bytes)?);
        }
        Self::parse_v8(bytes)
    }

    /// The summary of a record that cannot be imported (the select screen sorts
    /// it last): every field zero, as a zeroed version-8 record decodes.
    /// Assumed: the card it draws has no model and no level.
    #[must_use]
    pub fn blank() -> Self {
        Self {
            version: VERSION,
            last_outpost: 0,
            appearance_word: 0,
            pieces: [0; PIECE_SLOTS],
            dyes: [PieceDye {
                color: 0,
                material: 0,
            }; PIECE_SLOTS],
            campaign: 0,
            level: 0,
            is_pvp: false,
            helm_shown: false,
            dhuums_covenant: false,
            reforged: false,
            melandrus_accord: false,
            has_guild: false,
            guild_guid: Guid::new([0; 16]),
            piece_count: 0,
            primary_profession: 0,
            secondary_profession: 0,
        }
    }

    /// The summary of an 8-byte record (the leading `u32`) or one zero byte (0):
    /// that appearance word, campaign **1**, everything else zero. `PvP`, helm
    /// and the beta modes are false.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "masked to 4 bits before the cast"
    )]
    fn appearance_only(appearance_word: u32) -> Self {
        Self {
            campaign: 1,
            appearance_word,
            primary_profession: ((appearance_word >> 20) & 0xF) as u8,
            ..Self::blank()
        }
    }

    /// [`Self::parse`] of a version-8 record.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "every cast is preceded by a mask to at most 5 bits"
    )]
    fn parse_v8(bytes: &[u8]) -> Result<Self, CharacterSummaryError> {
        let mut cur = Cursor::new(bytes);
        let version = cur.u16_le()?;
        if version != VERSION {
            return Err(CharacterSummaryError::UnknownVersion { version });
        }
        if bytes.len() != V8_LEN {
            return Err(CharacterSummaryError::BadLength { len: bytes.len() });
        }

        let last_outpost = cur.u16_le()?;
        let _last_time_played = cur.u32_le()?;
        let appearance = cur.u32_le()?;
        let guild_hall_guid = cur.array::<16>()?;
        let flags = cur.u16_le()?;
        // +0x1e: bits 0 and 1 are two beta modes; the rest of it and +0x1f are
        // padding, never read.
        let modes = cur.u8()? & BETA_MODE_BITS;
        cur.skip(1)?;
        let piece_count = cur.u8()?;
        // +0x21 padding, +0x25 pieces[5]. The padding is stepped over for the
        // same reason as the first region; every byte of a piece is a field.
        cur.skip(4)?;
        let mut pieces = [0u16; PIECE_SLOTS];
        let mut dyes = [PieceDye {
            color: 0,
            material: 0,
        }; PIECE_SLOTS];
        for (slot, dye) in pieces.iter_mut().zip(dyes.iter_mut()) {
            *slot = cur.u16_le()?;
            dye.color = cur.u16_le()?;
            dye.material = cur.u8()?;
        }

        Ok(Self {
            version,
            last_outpost,
            appearance_word: appearance,
            pieces,
            dyes,
            campaign: (flags & 0xF) as u8,
            level: ((flags >> 4) & 0x1F) as u8,
            is_pvp: (flags >> 9) & 1 == 1,
            helm_shown: (flags >> 14) & 1 == 1,
            dhuums_covenant: (flags >> 15) & 1 == 1,
            reforged: modes & 1 == 1,
            melandrus_accord: (modes >> 1) & 1 == 1,
            has_guild: guild_hall_guid != [0u8; 16],
            guild_guid: Guid::new(guild_hall_guid),
            piece_count,
            primary_profession: ((appearance >> 20) & 0xF) as u8,
            secondary_profession: ((flags >> 10) & 0xF) as u8,
        })
    }

    /// The worn armour as composite item ids: the [`pieces`](Self::pieces)
    /// prefix that [`piece_count`](Self::piece_count) declares.
    ///
    /// This is `eden_assets::composite::resolve`'s `worn` argument.
    ///
    /// **Clamped rather than trusted.** `piece_count` is a `u8` off the wire
    /// and the array is five slots wide; a record declaring more yields the
    /// five that exist rather than an error, because the count is *surfaced,
    /// not interpreted*.
    #[must_use]
    pub fn worn(&self) -> &[u16] {
        let count = usize::from(self.piece_count).min(PIECE_SLOTS);
        self.pieces.get(..count).unwrap_or(&self.pieces)
    }

    /// The worn armour's dyes: the [`dyes`](Self::dyes) prefix that
    /// [`piece_count`](Self::piece_count) declares.
    ///
    /// Index-for-index with [`worn`](Self::worn) — the two are the same
    /// `pieces[]` slots split by field, so `worn()[i]` and `worn_dyes()[i]`
    /// are one piece. Clamped identically, and for the identical reason.
    ///
    /// A consumer pairs them into `eden_assets::composite::WornPiece` and
    /// hands the result to `resolve_dyed`.
    #[must_use]
    pub fn worn_dyes(&self) -> &[PieceDye] {
        let count = usize::from(self.piece_count).min(PIECE_SLOTS);
        self.dyes.get(..count).unwrap_or(&self.dyes)
    }
}

/// Why decoding a [`CharacterSummary`] failed.
///
/// Allocation-free, and every variant carries numbers rather than bytes:
/// the summary is material no error string may quote.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CharacterSummaryError {
    /// The buffer is too short to hold even the version word.
    ///
    /// Distinct from [`Self::BadLength`] because it is the one failure that
    /// happens *before* the version is known, so nothing can be said about
    /// which layout was expected.
    #[error(transparent)]
    Cursor(#[from] CursorError),

    /// The version word is not [`VERSION`] nor one the client upgrades
    /// (3–7).
    ///
    /// The decode stops here rather than parsing on. The client refuses exactly
    /// these too.
    #[error("character summary version {version} is not the supported version {VERSION}")]
    UnknownVersion {
        /// The version word read from `+0x00`.
        version: u16,
    },

    /// A version-8 summary that is not [`V8_LEN`] bytes.
    ///
    /// Both truncation and over-length land here. The wire reserve is 64 and
    /// the version-8 struct is 62; the two spare bytes belong to no field.
    #[error("a version {VERSION} character summary is {V8_LEN} bytes; this one is {len}")]
    BadLength {
        /// The buffer's actual length in bytes.
        len: usize,
    },
}

#[cfg(test)]
mod tests;
