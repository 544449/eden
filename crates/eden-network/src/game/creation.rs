//! Character creation on the game link: the five `CtoS` encoders and the four
//! `StoC` decoders of the client's character creation.
//!
//! [`super::session::GameSession`] sequences them; this module says what the
//! bytes are and nothing about when they are sent.
//!
//! # The messages
//!
//! | Dir | Opcode | Message | Wire after the opcode word |
//! |---|---|---|---|
//! | `StoC` | 393 | creation data begin | nothing |
//! | `CtoS` | 137 `0x89` | its ack | nothing |
//! | `StoC` | 394 | creation data end | nothing |
//! | `CtoS` | 138 `0x8A` | its ack | nothing |
//! | `CtoS` | 96 `0x60` | `GAME_CMSG_CHAR_CREATION_CHANGE_PROF` | `u8 chapter, u8 profession` |
//! | `CtoS` | 132 `0x84` | `GAME_CMSG_ITEM_UPDATE_EQUIPPED_COLOR` | `u8 equipSlot, u8 color` |
//! | `CtoS` | 139 `0x8B` | `GAME_CMSG_CHAR_CREATION_CONFIRM` | `wstr[20] name, u32 appearance, u32 0, u32 flags` |
//! | `StoC` | 392 | creation complete | `Guid, wstr[20] name, u16 map, u16 n + u8[n] summary` |
//! | `StoC` | 395 | creation error | `u32 error` |
//!
//! **The two acks are acks.** GWCA calls 137 and 138
//! `CHAR_CREATION_REQUEST_PLAYER` / `_ARMORS`; the client sends them only in
//! answer to `393`/`394`.

//! # Field lists
//!
//! The `StoC` field lists are [`super::table`]'s rows. The `CtoS` lists:
//!
//! | `CtoS` | Descriptors | Wire size |
//! |---|---|---|
//! | 137, 138 | none | 2 bytes, the opcode alone |
//! | 96, 132 | `{0x104, 0x104}` | 4 bytes |
//! | 139 | `{0x1417, 0x805, 0x404}` | `16 + 2·len` bytes |
//!
//! # The typed pieces live where their types already are
//!
//! The appearance word is **not** typed here. Its reader,
//! `eden_assets::composite::appearance::Appearance`, holds the appearance
//! slots; its packer is `Appearance::to_word` beside it. This
//! crate may name only `eden-core` and `eden-compress`, so [`CreateCharacter`]
//! takes the packed `u32`, which is all the wire carries. A second `Appearance`
//! here would be two copies of one table.
//!
//! # Untrusted input
//!
//! Only the four `StoC` decoders read server bytes, and they read them through
//! [`mod@super::decode`], whose answers are not restated:
//!
//! 1. **Minimum valid input.** Two bytes: `393` and `394` are the opcode word
//!    alone. `395` is 6 bytes; `392` is at least 24.
//! 2. **Maximum allocation.** A [`CreatedCharacter`] owns at most 19 UTF-16
//!    units and [`CHARACTER_SUMMARY_MAX`] bytes. The table's array reserve for
//!    the summary is 1,024, and **Eden refuses anything past 64** —
//!    the client takes at most 64. Nothing is sized from a wire count.
//! 3. **Truncation** is [`mod@super::decode`]'s "need more bytes":
//!    [`CreationMessage::from_message`] takes a whole message.
//! 4. **Unknown opcode.** [`CreationMessage::from_message`] answers `None` for
//!    every opcode that is not one of the four; the fatal cases are
//!    [`mod@super::decode`]'s.
//!
//! # Personal data
//!
//! The name in `139` and `392` is a character name, and the `Guid` in `392`
//! is a character GUID (`crates/eden-account/src/lib.rs` holds the redaction
//! table). [`CreationName`] and [`CreatedCharacter`] print neither in `Debug`,
//! and no error here carries a payload byte. The readouts are named
//! `…_on_wire` so a grep finds every site that takes one out.

use crate::game::decode::{Field, Message};
use crate::game::encode::{encode, write_opcode};
use crate::game::error::GameEncodeError;
use crate::game::opcode::{CtosOpcode, StocOpcode};

// --- Opcodes ---------------------------------------------------------------

/// `CtoS 96` `GAME_CMSG_CHAR_CREATION_CHANGE_PROF`: chapter, profession.
pub const CTOS_SET_PROFESSION: u16 = CtosOpcode::SynthSetProfession.code();
/// `CtoS 132` `GAME_CMSG_ITEM_UPDATE_EQUIPPED_COLOR`: equip slot, colour.
pub const CTOS_ITEM_SET_COLOR: u16 = CtosOpcode::PvmItemSetColor.code();
/// `CtoS 137`: acknowledges the creation data's begin.
pub const CTOS_ACK_CREATION_DATA_BEGIN: u16 = CtosOpcode::AckCreationDataBegin.code();
/// `CtoS 138`: acknowledges the creation data's end.
pub const CTOS_ACK_CREATION_DATA_END: u16 = CtosOpcode::AckCreationDataEnd.code();
/// `CtoS 139` `GAME_CMSG_CHAR_CREATION_CONFIRM`: name, appearance pair, flags.
pub const CTOS_CREATE_CHARACTER: u16 = CtosOpcode::CreateCharacter.code();

/// `StoC` creation complete.
pub const STOC_CREATION_COMPLETE: u16 = StocOpcode::CreationComplete.code();
/// `StoC` creation data begin.
pub const STOC_CREATION_DATA_BEGIN: u16 = StocOpcode::CreationDataBegin.code();
/// `StoC` creation data end.
pub const STOC_CREATION_DATA_END: u16 = StocOpcode::CreationDataEnd.code();
/// `StoC` creation error.
pub const STOC_CREATION_ERROR: u16 = StocOpcode::CreationError.code();

/// The message name for each `StoC` opcode above, checked against
/// [`super::table`] by a test so a transposed constant cannot pass.
#[must_use]
pub const fn creation_opcodes() -> [(u16, &'static str); 4] {
    [
        (STOC_CREATION_COMPLETE, "CreationComplete"),
        (STOC_CREATION_DATA_BEGIN, "CreationDataBegin"),
        (STOC_CREATION_DATA_END, "CreationDataEnd"),
        (STOC_CREATION_ERROR, "CreationError"),
    ]
}

// --- Outbound descriptor lists (see the module docs' grade table) ----------

/// `{u8 chapter, u8 profession}`, from [`super::ctos::send_format`] (one copy).
const FIELDS_SET_PROFESSION: &[u32] = match super::ctos::send_format(CTOS_SET_PROFESSION) {
    Some(fields) => fields,
    None => &[],
};
/// `{u8 equipSlot, u8 color}`, from [`super::ctos::send_format`] (one copy).
const FIELDS_ITEM_SET_COLOR: &[u32] = match super::ctos::send_format(CTOS_ITEM_SET_COLOR) {
    Some(fields) => fields,
    None => &[],
};
/// `{wstr[20] name, blob(8) appearance[2], u32 flags}` — the client's send
/// format (`0x1417, 0x805, 0x404`), kept in one place: [`super::ctos::send_format`].
pub(crate) const FIELDS_CREATE_CHARACTER: &[u32] =
    match super::ctos::send_format(CTOS_CREATE_CHARACTER) {
        Some(fields) => fields,
        None => &[],
    };

// --- Bounds ----------------------------------------------------------------

/// The longest name the wire carries, in UTF-16 units: `wchar_t[20]` less the
/// NUL, and the encoder's `units < 20` check.
pub const NAME_MAX_UNITS: usize = 19;

/// The bound the client sets on `392`'s summary.
pub const CHARACTER_SUMMARY_MAX: usize = 64;

/// The seven armour slots the preview dyes, as the client's equip-slot ids.
pub const EQUIP_SLOTS: usize = 7;

/// The order the client's profession change sends the seven dyes
/// in.
pub const PREVIEW_SLOT_ORDER: [u8; EQUIP_SLOTS] = [4, 2, 3, 6, 5, 0, 1];

/// The highest profession id: the client has eleven professions, and the
/// appearance word's profession field is below 11.
pub const PROFESSION_MAX: u8 = 10;

// --- CreateFlags -----------------------------------------------------------

/// `139`'s `createFlags`: the three "beta" mode boxes of a role-play create.
///
/// The boxes' labels are the strings `0x137ae` (Dhuum), `0x13806` (Melandru)
/// and `0x137b0` (Reforged). A `PvP` create always sends [`Self::NONE`]:
/// entering the `PvP` create clears all three.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct CreateFlags(u32);

impl CreateFlags {
    /// No box ticked. Every `PvP` create.
    pub const NONE: Self = Self(0);
    /// "Reforged Mode" (string `0x137b0`).
    pub const REFORGED_MODE: Self = Self(0x1);
    /// "Dhuum's Covenant" (string `0x137ae`).
    pub const DHUUMS_COVENANT: Self = Self(0x2);
    /// "Melandru's Accord" (string `0x13806`).
    pub const MELANDRUS_ACCORD: Self = Self(0x4);
    /// Every bit the client can produce.
    pub const ALL: Self = Self(0x7);

    /// The flags for these bits, or `None` if a bit outside
    /// [`Self::ALL`] is set — the client cannot produce one.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// The wire value.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Both sets of flags.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every flag in `other` is set here.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

// --- CreationName ----------------------------------------------------------

/// A character name as `139` carries it: 1..=[`NAME_MAX_UNITS`] UTF-16 units,
/// no NUL.
///
/// **This is the wire's bound, not the client's name rules.** Those —
/// the client's per-territory lengths and character rules —
/// live only in `eden-ui`, which validates
/// before a name reaches this type.
///
/// `Debug` prints the length only: a character name is personal data.
#[derive(Clone, PartialEq, Eq)]
pub struct CreationName {
    units: Vec<u16>,
}

impl core::fmt::Debug for CreationName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "CreationName({} units)", self.units.len())
    }
}

/// Why a string cannot be sent as a character name.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CreationNameError {
    /// No units at all.
    #[error("a character name cannot be empty")]
    Empty,
    /// More than [`NAME_MAX_UNITS`] UTF-16 units.
    #[error("a character name of {units} UTF-16 units exceeds {NAME_MAX_UNITS}")]
    TooLong {
        /// The length, in UTF-16 units.
        units: usize,
    },
    /// A NUL unit, which would end the name early.
    #[error("a character name cannot contain NUL")]
    Nul,
}

impl CreationName {
    /// The name as UTF-16.
    ///
    /// # Errors
    ///
    /// [`CreationNameError`]: empty, over [`NAME_MAX_UNITS`] units, or
    /// containing NUL.
    pub fn new(name: &str) -> Result<Self, CreationNameError> {
        let units: Vec<u16> = name.encode_utf16().collect();
        Self::from_units(&units)
    }

    /// The name from raw UTF-16 units.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn from_units(units: &[u16]) -> Result<Self, CreationNameError> {
        if units.is_empty() {
            return Err(CreationNameError::Empty);
        }
        if units.len() > NAME_MAX_UNITS {
            return Err(CreationNameError::TooLong { units: units.len() });
        }
        if units.contains(&0) {
            return Err(CreationNameError::Nul);
        }
        Ok(Self {
            units: units.to_vec(),
        })
    }

    /// The length in UTF-16 units.
    #[must_use]
    pub fn len_units(&self) -> usize {
        self.units.len()
    }

    fn to_utf16le(&self) -> Vec<u8> {
        self.units.iter().flat_map(|u| u.to_le_bytes()).collect()
    }
}

// --- Outbound messages -----------------------------------------------------

/// `CtoS 137`, the opcode word alone.
#[must_use]
pub fn encode_ack_creation_data_begin(provenance: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(2);
    write_opcode(&mut out, CTOS_ACK_CREATION_DATA_BEGIN, provenance);
    out
}

/// `CtoS 138`, the opcode word alone.
#[must_use]
pub fn encode_ack_creation_data_end(provenance: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(2);
    write_opcode(&mut out, CTOS_ACK_CREATION_DATA_END, provenance);
    out
}

/// The profession preview: one `CtoS 96`, then seven `CtoS 132`.
///
/// Sent on entering creation, on every campaign pick (with the current
/// profession) and on every profession pick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProfessionPreview {
    chapter: u8,
    profession: u8,
    colors: [u8; EQUIP_SLOTS],
}

impl ProfessionPreview {
    /// A preview of `profession` under `chapter`, with `colors` indexed by
    /// the client's equip-slot id (`0..7`).
    ///
    /// `chapter` is `0` for every `PvP` create and `1..=3` (Prophecies,
    /// Factions, Nightfall) for a role-play one — the account's current chapter.
    /// It is carried raw: the wire is a byte and nothing on this side reads it.
    ///
    /// `None` for a profession past [`PROFESSION_MAX`].
    #[must_use]
    pub const fn new(chapter: u8, profession: u8, colors: [u8; EQUIP_SLOTS]) -> Option<Self> {
        if profession > PROFESSION_MAX {
            return None;
        }
        Some(Self {
            chapter,
            profession,
            colors,
        })
    }

    /// The eight messages, in the client's order: `96`, then `132` for slots
    /// [`PREVIEW_SLOT_ORDER`].
    ///
    /// # Errors
    ///
    /// [`GameEncodeError`], unreachable: the values are bytes and the
    /// descriptors are one-byte integers.
    pub fn encode(&self, provenance: bool) -> Result<Vec<Vec<u8>>, GameEncodeError> {
        let mut out = Vec::with_capacity(EQUIP_SLOTS.saturating_add(1));
        let mut set = Vec::with_capacity(4);
        encode(
            &mut set,
            CTOS_SET_PROFESSION,
            FIELDS_SET_PROFESSION,
            &[
                Field::Int(u32::from(self.chapter)),
                Field::Int(u32::from(self.profession)),
            ],
            provenance,
        )?;
        out.push(set);
        for slot in PREVIEW_SLOT_ORDER {
            let color = self
                .colors
                .get(usize::from(slot))
                .copied()
                .unwrap_or_default();
            let mut dye = Vec::with_capacity(4);
            encode(
                &mut dye,
                CTOS_ITEM_SET_COLOR,
                FIELDS_ITEM_SET_COLOR,
                &[Field::Int(u32::from(slot)), Field::Int(u32::from(color))],
                provenance,
            )?;
            out.push(dye);
        }
        Ok(out)
    }
}

/// `CtoS 139` — the only message that carries the name and the appearance.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CreateCharacter {
    /// The name, already bounded.
    pub name: CreationName,
    /// The packed appearance word — `eden_assets`'s `Appearance::to_word`.
    /// Bit positions are the client's.
    pub appearance: u32,
    /// The beta boxes; [`CreateFlags::NONE`] for `PvP`.
    pub flags: CreateFlags,
}

impl CreateCharacter {
    /// The wire bytes. The `blob(8)` is the pair of appearance words; the
    /// second (`appearance_hi`) is always `0`.
    ///
    /// # Errors
    ///
    /// [`GameEncodeError`], unreachable: [`CreationName`] already enforces
    /// the string bound.
    pub fn encode(&self, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
        const APPEARANCE_HI: u32 = 0;
        let name = self.name.to_utf16le();
        let [a0, a1, a2, a3] = self.appearance.to_le_bytes();
        let [h0, h1, h2, h3] = APPEARANCE_HI.to_le_bytes();
        let pair = [a0, a1, a2, a3, h0, h1, h2, h3];
        let mut out = Vec::new();
        encode(
            &mut out,
            CTOS_CREATE_CHARACTER,
            FIELDS_CREATE_CHARACTER,
            &[
                Field::Text(&name),
                Field::Blob(&pair),
                Field::Int(self.flags.bits()),
            ],
            provenance,
        )?;
        Ok(out)
    }
}

// --- Inbound messages ------------------------------------------------------

/// `392`, decoded: the character the server made.
///
/// The client then asks `CtoA 10` with this name.
///
/// `Debug` prints the map and two lengths: the name and the `Guid` are
/// personal data.
#[derive(Clone, PartialEq, Eq)]
pub struct CreatedCharacter {
    guid: [u8; 16],
    name: Vec<u16>,
    map_id: u16,
    summary: Vec<u8>,
}

impl core::fmt::Debug for CreatedCharacter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CreatedCharacter")
            .field("map_id", &self.map_id)
            .field("name_units", &self.name.len())
            .field("summary_bytes", &self.summary.len())
            .finish_non_exhaustive()
    }
}

impl CreatedCharacter {
    /// The map the character loads into. 248 for a `PvP` create, the starting
    /// outpost for a role-play one.
    #[must_use]
    pub const fn map_id(&self) -> u16 {
        self.map_id
    }

    /// The `Guid`. Assumed: the new character's id.
    #[must_use]
    pub const fn guid_on_wire(&self) -> &[u8; 16] {
        &self.guid
    }

    /// The server's spelling of the name, which is what the client sends back
    /// in `CtoA 10`. At most [`NAME_MAX_UNITS`] units.
    #[must_use]
    pub fn name_units_on_wire(&self) -> &[u16] {
        &self.name
    }

    /// The character summary, at most [`CHARACTER_SUMMARY_MAX`] bytes, raw.
    /// `eden_account::msg::CharacterSummary` parses it.
    #[must_use]
    pub fn summary_on_wire(&self) -> &[u8] {
        &self.summary
    }
}

/// `395`, decoded.
///
/// The create screen is usable again and shows the error: the three codes
/// below have their own text, any other code shows the generic net-error text.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct CreationRejected {
    /// The client's net-error code, a `u32`.
    pub code: u32,
}

impl CreationRejected {
    /// `25`: "You already have a character with the name …".
    pub const NAME_IS_YOURS: u32 = 25;
    /// `29`: "… is already in use by another player".
    pub const NAME_IN_USE: u32 = 29;
    /// `31`: "… not permitted".
    pub const NAME_NOT_PERMITTED: u32 = 31;
}

/// One of the four creation `StoC` messages.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CreationMessage {
    /// `393`. The client acks with `137` once the connection is up.
    DataBegin,
    /// `394`. The client acks with `138` and opens the create screen.
    DataEnd,
    /// `392`.
    Complete(CreatedCharacter),
    /// `395`.
    Rejected(CreationRejected),
}

/// Why a decoded message could not be typed as a creation message.
///
/// `Copy` and payload-free, like the walker's own error.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CreationDecodeError {
    /// The fields were not the shape the table declares. Unreachable while
    /// the table and the walker agree.
    #[error("StoC {opcode} decoded with an unexpected field shape")]
    FieldShape {
        /// The opcode.
        opcode: u16,
    },
    /// `392`'s summary exceeds [`CHARACTER_SUMMARY_MAX`], which the client
    /// refuses.
    #[error("the creation summary is {bytes} bytes, over {CHARACTER_SUMMARY_MAX}")]
    SummaryOverBound {
        /// The summary length the server declared.
        bytes: usize,
    },
}

impl CreationMessage {
    /// Types an already-decoded message, or `None` if it is not one of the
    /// four.
    ///
    /// # Errors
    ///
    /// [`CreationDecodeError::FieldShape`] or
    /// [`CreationDecodeError::SummaryOverBound`].
    pub fn from_message(message: &Message<'_>) -> Result<Option<Self>, CreationDecodeError> {
        let opcode = message.opcode();
        let shape = CreationDecodeError::FieldShape { opcode };
        let typed = match opcode {
            STOC_CREATION_DATA_BEGIN if message.fields.is_empty() => Self::DataBegin,
            STOC_CREATION_DATA_END if message.fields.is_empty() => Self::DataEnd,
            STOC_CREATION_ERROR => match message.fields.as_slice() {
                [Field::Int(code)] => Self::Rejected(CreationRejected { code: *code }),
                _ => return Err(shape),
            },
            STOC_CREATION_COMPLETE => Self::Complete(Self::read_complete(message)?),
            STOC_CREATION_DATA_BEGIN | STOC_CREATION_DATA_END => return Err(shape),
            _ => return Ok(None),
        };
        Ok(Some(typed))
    }

    /// `392`'s four fields: `{0x1005, 0x1417, 0x204, 0x4000b + 0x6}`.
    fn read_complete(message: &Message<'_>) -> Result<CreatedCharacter, CreationDecodeError> {
        let shape = CreationDecodeError::FieldShape {
            opcode: STOC_CREATION_COMPLETE,
        };
        let [
            Field::Blob(guid),
            Field::Text(name),
            Field::Int(map_id),
            Field::Array { elements, .. },
        ] = message.fields.as_slice()
        else {
            return Err(shape);
        };
        if elements.len() > CHARACTER_SUMMARY_MAX {
            return Err(CreationDecodeError::SummaryOverBound {
                bytes: elements.len(),
            });
        }
        Ok(CreatedCharacter {
            guid: <[u8; 16]>::try_from(*guid).map_err(|_| shape)?,
            name: Field::Text(name).text().ok_or(shape)?.collect(),
            map_id: u16::try_from(*map_id).map_err(|_| shape)?,
            summary: elements.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests;
