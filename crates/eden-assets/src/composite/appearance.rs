//! The character appearance word: eight bitfields, unpacked through the
//! client's own compiled-in appearance-slot table.
//!
//! A character's whole visual identity — which campaign it was made in, which
//! profession, its sex, height, face, hair and skin — travels as a single
//! `u32`. It is the word in the pregame character summary and the same word the
//! char-client property block carries in world. Nothing about it is a hash or a
//! name: it is eight `(shift, bits)` extractions from one table.
//!
//! # The table is a constant
//!
//! The appearance unpack reads the appearance-slot table's entry `[slot]` and
//! returns `(appearance >> shift) & ((1 << bits) - 1)`. The table is compiled
//! into the client, so [`S_APPEARANCE_SLOT`] is a constant here.
//!
//! Each row stores its own index and the client checks that
//! index on every call, which makes the table
//! self-validating. `slot_field_is_its_own_index` reproduces that check as a
//! test rather than as a runtime cost, because [`AppearanceSlot`] makes the
//! out-of-range case unrepresentable.
//!
//! # What this module accepts and refuses
//!
//! [`unpack`] accepts every `u32` — so does the client, and the eight fields
//! are an exact partition of all 32 bits (`fields_partition_the_word`), so no
//! bit pattern is malformed *as a word*. Three of the extracted **values**
//! can still be out of range, and that is where [`Appearance::from_word`]
//! stops:
//!
//! | field | width | client's own bound | out of range |
//! |---|---|---|---|
//! | race | 2 bits, `0..=3` | below 3 | `3` |
//! | profession | 4 bits, `0..=15` | below 11 | `11..=15` |
//! | sex | 1 bit | below 2 | unreachable |
//!
//! The client refuses all three;
//! Eden returns [`AppearanceError`]. Height is a signed 4-bit field and every
//! one of its 16 encodings is valid, so it cannot fail.

use super::layout::{CHAR_APPEARANCE_SEXES, CHAR_PROFESSIONS, Profession, Sex};

/// The appearance-slot table's size: the bound the appearance unpack
/// checks its `slot` argument against.
///
/// The client traps on a slot past the table.
pub const APPEARANCE_SLOTS: usize = 8;

/// How many races — campaigns of origin — exist.
///
/// The client traps on a race of 3. What the value *means* is the campaign a
/// character was created in, not a biological race: the id-list lookup reaches
/// a race index from a profession's home chapter through the profession-chapter
/// table when a list is empty
/// (`super::data::CompositeData::ids_with_fallback`), which only makes sense if
/// the two index the same axis.
pub const CHAR_APPEARANCE_RACES: usize = 3;

/// A race index, `0..CHAR_APPEARANCE_RACES` — the campaign a character was
/// created in.
///
/// Assumed: 0 is Prophecies/core, 1 Factions, 2 Nightfall — from the profession-chapter
/// table mapping professions 7 and 8 to chapter 2 and 9 and 10 to chapter 3, on the
/// usual profession id ordering. The indices stay numbered, exactly as [`Profession`]
/// and [`Sex`] do.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Race(u8);

impl Race {
    /// The race with this index, or `None` at or past the client's own
    /// asserted bound.
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if (index as usize) < CHAR_APPEARANCE_RACES {
            Some(Self(index))
        } else {
            None
        }
    }

    /// This race's index.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// One row of the appearance-slot table: `{ slot, shift, bits }`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AppearanceSlotDesc {
    /// The row's own index. The client requires this to equal the index it was
    /// fetched with.
    pub slot: u32,
    /// How far right to shift the appearance word.
    pub shift: u32,
    /// How many bits survive the shift.
    pub bits: u32,
}

/// The appearance field: which of the eight fields to extract.
///
/// The names are from the consumer of each slot — the face-id getter unpacks slot 0,
/// the hair-colour getter slot 1, the hair id getter slot 2, the skin-colour getter
/// slot 7, and the composite player constructor stores slots 3, 4 and 6 as the
/// profession, race and sex. Slot 5 is the one the scale function sign-extends.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum AppearanceSlot {
    /// Slot 0 — face style, 5 bits at 15. A flat index across all three
    /// races' face sets, not an index into the character's own race.
    FaceStyle = 0,
    /// Slot 1 — hair colour, 5 bits at 10.
    HairColour = 1,
    /// Slot 2 — hair style, 6 bits at 24.
    HairStyle = 2,
    /// Slot 3 — primary profession, 4 bits at 20.
    Profession = 3,
    /// Slot 4 — race / campaign of origin, 2 bits at 30.
    Race = 4,
    /// Slot 5 — height, 4 bits at 1, two's complement.
    Height = 5,
    /// Slot 6 — sex, 1 bit at 0.
    Sex = 6,
    /// Slot 7 — skin colour, 5 bits at 5.
    SkinColour = 7,
}

impl AppearanceSlot {
    /// This slot's row of the table.
    ///
    /// A `match` rather than an index: the enum has exactly
    /// [`APPEARANCE_SLOTS`] variants, so the client's
    /// slot bound is made unrepresentable
    /// instead of being re-checked. [`S_APPEARANCE_SLOT`] is built from this,
    /// so the two cannot drift.
    #[must_use]
    pub const fn desc(self) -> AppearanceSlotDesc {
        let (slot, shift, bits) = match self {
            Self::FaceStyle => (0, 15, 5),
            Self::HairColour => (1, 10, 5),
            Self::HairStyle => (2, 24, 6),
            Self::Profession => (3, 20, 4),
            Self::Race => (4, 30, 2),
            Self::Height => (5, 1, 4),
            Self::Sex => (6, 0, 1),
            Self::SkinColour => (7, 5, 5),
        };
        AppearanceSlotDesc { slot, shift, bits }
    }

    /// Every slot, in table order. Useful for exhaustive tests and for
    /// building [`S_APPEARANCE_SLOT`].
    pub const ALL: [Self; APPEARANCE_SLOTS] = [
        Self::FaceStyle,
        Self::HairColour,
        Self::HairStyle,
        Self::Profession,
        Self::Race,
        Self::Height,
        Self::Sex,
        Self::SkinColour,
    ];
}

/// the appearance-slot table (8 rows), the compiled-in table itself.
pub const S_APPEARANCE_SLOT: [AppearanceSlotDesc; APPEARANCE_SLOTS] = [
    AppearanceSlot::FaceStyle.desc(),
    AppearanceSlot::HairColour.desc(),
    AppearanceSlot::HairStyle.desc(),
    AppearanceSlot::Profession.desc(),
    AppearanceSlot::Race.desc(),
    AppearanceSlot::Height.desc(),
    AppearanceSlot::Sex.desc(),
    AppearanceSlot::SkinColour.desc(),
];

/// The appearance unpack: one field out of the appearance word.
///
/// The client's appearance unpack, without its two assertions:
///
/// ```text
/// return (1 << (data[slot].bits & 0x1f)) - 1 & appearance >> (data[slot].shift & 0x1f);
/// ```
///
/// The `& 0x1f` on both shift amounts is the 32-bit shift masking, and
/// [`u32::wrapping_shr`] / [`u32::wrapping_shl`] reproduce it exactly. It
/// cannot be reached here — no row has a shift or width above 30 — but the
/// wrapping forms are used anyway so this stays the client's arithmetic exactly
/// rather than a reinterpretation.
#[must_use]
pub fn unpack(slot: AppearanceSlot, appearance: u32) -> u32 {
    let desc = slot.desc();
    let mask = 1_u32.wrapping_shl(desc.bits).wrapping_sub(1);
    appearance.wrapping_shr(desc.shift) & mask
}

/// Ways an appearance word can carry a value the client would refuse.
#[derive(Debug, thiserror::Error, PartialEq, Eq, Clone, Copy)]
#[non_exhaustive]
pub enum AppearanceError {
    /// The 2-bit race field held `3`, and there are only three races.
    /// The client traps.
    #[error("race {value} is not below CHAR_APPEARANCE_RACES ({CHAR_APPEARANCE_RACES})")]
    Race {
        /// The value read out of bits 30..=31.
        value: u32,
    },

    /// The 4-bit profession field held `11..=15`, and there are eleven
    /// professions. The client traps.
    #[error("profession {value} is not below CHAR_PROFESSIONS ({CHAR_PROFESSIONS})")]
    Profession {
        /// The value read out of bits 20..=23.
        value: u32,
    },

    /// The 1-bit sex field held something outside `0..CHAR_APPEARANCE_SEXES`.
    ///
    /// Unreachable from a `u32` — the field is one bit and the bound is two —
    /// and it is a variant rather than an `unwrap` because the alternative is
    /// a panic on a production path for a case the type system happens to
    /// exclude today.
    #[error("sex {value} is not below CHAR_APPEARANCE_SEXES ({CHAR_APPEARANCE_SEXES})")]
    Sex {
        /// The value read out of bit 0.
        value: u32,
    },

    /// [`Appearance::to_word`]: a field holds a value its slot's width cannot
    /// carry — face, hair or skin past their 5 or 6 bits, or a height outside
    /// `-8..=7`. The client's packer masks silently; Eden refuses.
    #[error("{slot:?} value {value} does not fit its field")]
    FieldOverflow {
        /// The slot that overflowed.
        slot: AppearanceSlot,
        /// The value, widened so a negative height is carried as itself.
        value: i64,
    },
}

/// The appearance pack for one slot: the value shifted into place, or
/// `None` if it does not fit the slot's width.
fn pack_checked(slot: AppearanceSlot, value: u32) -> Option<u32> {
    let desc = slot.desc();
    let mask = 1_u32.wrapping_shl(desc.bits).wrapping_sub(1);
    (value & !mask == 0).then(|| value.wrapping_shl(desc.shift))
}

/// One character's appearance, every field extracted and the three bounded
/// ones checked.
///
/// This is the whole of what the appearance word says. Three of the fields
/// choose *which files* a character is built from — [`Appearance::race`],
/// [`Appearance::profession`] and [`Appearance::sex`] — and the client refuses
/// to apply a change to any of them to a live composite for exactly that
/// reason (the composite player's appearance set returns 0;
/// the client). The other five change pixels or a
/// scalar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Appearance {
    /// Slot 0. A flat index across all three races' face sets;
    /// the face-id getter splits it back into `(race, index)` — see
    /// [`super::resolver`], which does not, because Eden does not read the
    /// table that splits it.
    pub face_style: u32,
    /// Slot 1, consumed by the hair-colour getter.
    pub hair_colour: u32,
    /// Slot 2, split by the old hair-style lookup the way `face_style` is
    /// split by the option counts.
    pub hair_style: u32,
    /// Slot 3. Selects both the id lists and, through the profession-chapter table, the
    /// race a missing list falls back to.
    pub profession: Profession,
    /// Slot 4 — the campaign of origin.
    pub race: Race,
    /// Slot 5, sign-extended from 4 bits to `-8..=7`. Drives model scale
    /// only; no file id depends on
    /// it, which is why this module carries the value and stops there.
    pub height: i8,
    /// Slot 6. Selects which of an item record's two five-word field sets is
    /// read — see [`super::CompositeItem::files`].
    pub sex: Sex,
    /// Slot 7, consumed by the skin-colour getter.
    pub skin_colour: u32,
}

/// The 4-bit height field as a two's-complement signed nibble: `v` below 8,
/// `v - 16` from 8. Masked to the nibble, so every input has an answer and no
/// cast can wrap.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "a masked nibble fits an i8"
)]
const fn height_from_nibble(raw: u32) -> i8 {
    let v = (raw & 0xF) as i8;
    if v < 8 { v } else { v.wrapping_sub(16) }
}

impl Appearance {
    /// Unpacks all eight slots and checks the three the client checks.
    ///
    /// # Errors
    ///
    /// [`AppearanceError::Race`] for race `3`, [`AppearanceError::Profession`]
    /// for professions `11..=15`. [`AppearanceError::Sex`] is unreachable.
    /// Every other bit pattern of every other field is valid, and no `u32`
    /// fails for any other reason — the eight fields partition all 32 bits, so
    /// there are no spare bits to be wrong.
    pub fn from_word(word: u32) -> Result<Self, AppearanceError> {
        let race_raw = unpack(AppearanceSlot::Race, word);
        let race = u8::try_from(race_raw)
            .ok()
            .and_then(Race::new)
            .ok_or(AppearanceError::Race { value: race_raw })?;

        let profession_raw = unpack(AppearanceSlot::Profession, word);
        let profession = u8::try_from(profession_raw)
            .ok()
            .and_then(Profession::new)
            .ok_or(AppearanceError::Profession {
                value: profession_raw,
            })?;

        let sex_raw = unpack(AppearanceSlot::Sex, word);
        let sex = u8::try_from(sex_raw)
            .ok()
            .and_then(Sex::new)
            .ok_or(AppearanceError::Sex { value: sex_raw })?;

        let height = height_from_nibble(unpack(AppearanceSlot::Height, word));

        Ok(Self {
            face_style: unpack(AppearanceSlot::FaceStyle, word),
            hair_colour: unpack(AppearanceSlot::HairColour, word),
            hair_style: unpack(AppearanceSlot::HairStyle, word),
            profession,
            race,
            height,
            sex,
            skin_colour: unpack(AppearanceSlot::SkinColour, word),
        })
    }

    /// Packs the eight fields back into the word — the inverse of
    /// [`Self::from_word`], and the word `CtoS 139` carries.
    ///
    /// The client's appearance pack masks each value to its width and ORs it
    /// in at its shift; the result is the composed word.
    ///
    /// # Errors
    ///
    /// [`AppearanceError::FieldOverflow`] for a value its field cannot hold.
    /// Profession, race and sex are already bounded by their types.
    pub fn to_word(&self) -> Result<u32, AppearanceError> {
        let overflow =
            |slot: AppearanceSlot, value: i64| AppearanceError::FieldOverflow { slot, value };
        let field = |slot: AppearanceSlot, value: u32| {
            pack_checked(slot, value).ok_or_else(|| overflow(slot, i64::from(value)))
        };
        // Two's complement in four bits: -8..=7 maps onto 8..=15, 0..=7.
        let height = (0..16u32)
            .find(|&raw| height_from_nibble(raw) == self.height)
            .ok_or_else(|| overflow(AppearanceSlot::Height, i64::from(self.height)))?;
        Ok(field(AppearanceSlot::FaceStyle, self.face_style)?
            | field(AppearanceSlot::HairColour, self.hair_colour)?
            | field(AppearanceSlot::HairStyle, self.hair_style)?
            | field(
                AppearanceSlot::Profession,
                u32::from(self.profession.index()),
            )?
            | field(AppearanceSlot::Race, u32::from(self.race.index()))?
            | field(AppearanceSlot::Height, height)?
            | field(AppearanceSlot::Sex, u32::from(self.sex.index()))?
            | field(AppearanceSlot::SkinColour, self.skin_colour)?)
    }
}

#[cfg(test)]
mod tests;
