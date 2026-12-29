//! The characters' own skin and hair colours: the appearance word's colour
//! fields to the two [`ColorShift`]s the composite player's base-component set
//! hands the skin-colour set / the hair-colour set ([`BodyColours`]).
//!
//! ```text
//! skin field ──split_skin_colour──► (race, index) ──skin_colours(race, sex, prof)──► records[first + index % count]
//! hair field ──split_hair_colour──► (race, index) ──hair_colours(race, sex, prof)──► records[first + index % count]
//! record (5 B, packed) ──colour convert──► ColorShift::decode
//! ```
//!
//! The tables are committed ([`super::body_colour_tables`],
//! [`BodyColourTables::client`]). [`BodyColourTables::parse`] still takes a
//! table's raw bytes, for a drift check against an executable.
//!
//! # The three parser questions
//!
//! - **Minimum input:** each kind's info table, a whole number (at least one)
//!   of [`COLOUR_RACE_ROW_LEN`] race rows, and two record arrays of whole
//!   5-byte records.
//! - **Maximum allocation:** one `(u32, u32)` per info entry (11 per race) and
//!   one `[u8; 5]` per record byte quintuple: the input's size.
//! - **Truncation / invalid offset:** a short info table or a ragged record
//!   array is [`BodyColourError::Shape`]; an entry that points past its
//!   records yields no colour for that character (the client refuses that).

use super::appearance::Appearance;
use super::color::ColorShift;
use super::model_plan::BodyColours;
use super::style::{StyleSplit, split_hair_colour, split_skin_colour};

/// the colour-info table's professions.
pub const COLOUR_PROFESSIONS: usize = 11;
/// One `{first, count}` entry.
const INFO_ENTRY: usize = 8;
/// One race's row of the colour-info table.
pub const COLOUR_RACE_ROW_LEN: usize = COLOUR_PROFESSIONS * INFO_ENTRY;
/// One packed colour record.
pub const COLOUR_RECORD_LEN: usize = 5;

/// One kind's bytes, as `eden_exedata` hands them back.
#[derive(Clone, Copy, Debug)]
pub struct ColourTableBytes<'a> {
    /// the colour-info table: `[race][profession] {u32 first, u32 count}`.
    pub info: &'a [u8],
    /// The records, sex 0 then sex 1.
    pub records: [&'a [u8]; 2],
}

/// Why the tables would not parse.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum BodyColourError {
    /// A table is not the size the accessor reads.
    #[error("the {kind} colour tables are not shaped as the client reads them")]
    Shape {
        /// `"hair"` or `"skin"`.
        kind: &'static str,
    },
}

/// One kind, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kind {
    info: Vec<(u32, u32)>,
    records: [Vec<[u8; COLOUR_RECORD_LEN]>; 2],
}

impl Kind {
    fn parse(bytes: ColourTableBytes<'_>, kind: &'static str) -> Result<Self, BodyColourError> {
        let shape = || BodyColourError::Shape { kind };
        if bytes.info.is_empty() || !bytes.info.len().is_multiple_of(COLOUR_RACE_ROW_LEN) {
            return Err(shape());
        }
        let info = bytes
            .info
            .as_chunks::<INFO_ENTRY>()
            .0
            .iter()
            .map(|e| {
                let word = |at: usize| {
                    e.get(at..at.saturating_add(4))
                        .and_then(|w| w.try_into().ok())
                        .map(u32::from_le_bytes)
                };
                Some((word(0)?, word(4)?))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(shape)?;
        let records = |r: &[u8]| -> Result<Vec<[u8; COLOUR_RECORD_LEN]>, BodyColourError> {
            if !r.len().is_multiple_of(COLOUR_RECORD_LEN) {
                return Err(shape());
            }
            Ok(r.as_chunks::<COLOUR_RECORD_LEN>().0.to_vec())
        };
        let [r0, r1] = bytes.records;
        Ok(Self {
            info,
            records: [records(r0)?, records(r1)?],
        })
    }

    /// The colour getter `(race, sex, profession)`'s record `index % count`.
    fn colour(&self, split: StyleSplit, a: &Appearance) -> Option<ColorShift> {
        let race = usize::from(split.race);
        let profession = usize::from(a.profession.index());
        let races = self.info.len().checked_div(COLOUR_PROFESSIONS)?;
        if race >= races || profession >= COLOUR_PROFESSIONS {
            return None;
        }
        let entry = race
            .checked_mul(COLOUR_PROFESSIONS)?
            .checked_add(profession)?;
        let &(first, count) = self.info.get(entry)?;
        let at = first.checked_add(split.index.checked_rem(count)?)?;
        let record = self
            .records
            .get(usize::from(a.sex.index()))?
            .get(usize::try_from(at).ok()?)?;
        Some(ColorShift::decode(*record))
    }
}

/// The client's skin and hair colour tables, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyColourTables {
    hair: Kind,
    skin: Kind,
}

impl BodyColourTables {
    /// The client's tables, as committed in [`super::body_colour_tables`].
    #[must_use]
    pub fn client() -> Self {
        use super::body_colour_tables as t;
        fn kind(info: &t::ColourInfo, records: [&[[u8; COLOUR_RECORD_LEN]]; 2]) -> Kind {
            Kind {
                info: info.iter().flatten().copied().collect(),
                records: records.map(<[_]>::to_vec),
            }
        }
        let [h0, h1] = &t::HAIR_RECORDS;
        let [s0, s1] = &t::SKIN_RECORDS;
        Self {
            hair: kind(&t::HAIR_INFO, [h0, h1]),
            skin: kind(&t::SKIN_INFO, [s0, s1]),
        }
    }

    /// Parses both kinds.
    ///
    /// # Errors
    ///
    /// [`BodyColourError::Shape`] for a table of the wrong size.
    pub fn parse(
        hair: ColourTableBytes<'_>,
        skin: ColourTableBytes<'_>,
    ) -> Result<Self, BodyColourError> {
        Ok(Self {
            hair: Kind::parse(hair, "hair")?,
            skin: Kind::parse(skin, "skin")?,
        })
    }

    /// The base-component set's two colours for `appearance`; `None` where the
    /// client would refuse (an empty or missing entry).
    #[must_use]
    pub fn colours(&self, appearance: &Appearance) -> BodyColours {
        BodyColours {
            skin: self.skin.colour(split_skin_colour(appearance), appearance),
            hair: self.hair.colour(split_hair_colour(appearance), appearance),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(count: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        // Race 0, profession 1: records 0..count; the rest empty.
        let mut info = vec![0u8; 4 * COLOUR_RACE_ROW_LEN];
        if let Some(slot) = info.get_mut(INFO_ENTRY + 4..INFO_ENTRY + 8) {
            slot.copy_from_slice(&count.to_le_bytes());
        }
        let n = usize::try_from(count).unwrap_or(0);
        let r0: Vec<u8> = (0_u8..=250)
            .cycle()
            .take(n.saturating_mul(COLOUR_RECORD_LEN))
            .collect();
        let r1: Vec<u8> = r0.iter().map(|b| b ^ 0xff).collect();
        (info, r0, r1)
    }

    #[test]
    fn a_short_or_ragged_table_is_refused() {
        let (info, r0, r1) = bytes(3);
        let ok = ColourTableBytes {
            info: &info,
            records: [&r0, &r1],
        };
        assert!(BodyColourTables::parse(ok, ok).is_ok());
        let short = ColourTableBytes {
            info: info.get(..8).unwrap_or_default(),
            records: [&r0, &r1],
        };
        assert!(BodyColourTables::parse(short, ok).is_err());
        // Six races parse; part of a race row does not.
        let mut six = info.clone();
        six.resize(6 * COLOUR_RACE_ROW_LEN, 0);
        let six = ColourTableBytes {
            info: &six,
            records: [&r0, &r1],
        };
        assert!(BodyColourTables::parse(six, six).is_ok());
        let mut half = info.clone();
        half.resize(4 * COLOUR_RACE_ROW_LEN + 5 * INFO_ENTRY, 0);
        let half = ColourTableBytes {
            info: &half,
            records: [&r0, &r1],
        };
        assert!(BodyColourTables::parse(half, ok).is_err());
        let ragged = ColourTableBytes {
            info: &info,
            records: [r0.get(..4).unwrap_or_default(), &r1],
        };
        assert!(BodyColourTables::parse(ok, ragged).is_err());
    }
}
