//! Skill data: the client's compiled-in skill table, read from the user's
//! game executable at runtime, and the one skill description every surface shows
//! (tiers 0 and 1).
//!
//! ```text
//! the game executable ──eden_exedata::idiom::skill_tables──> the skill, energy,
//!        attribute and title tables (bytes)
//!        ──SkillData::decode──> SkillRecord per skill id + the three side columns
//!        ──encode_skill_description──> eden_text::CodedString
//! ```
//!
//! **No client table is in Eden**: [`SkillData::from_exe`]
//! locates every table in the player's executable, never by a fixed address. Tests
//! carry synthetic rows; retail checks are `#[ignore]`d and need `EDEN_GAME_EXE` (or a
//! game executable beside `EDEN_GAME_DAT`).
//!
//! **One description assembler**:
//! [`encode_skill_description`] and its three wrappers. The tooltip,
//! the skills window, the skill card and the unlock blurb differ only in the
//! ranks and `concise` they pass.
//!
//! # Binary parsing
//!
//! [`SkillData::decode`] takes the four tables' bytes with their
//! `(count, stride)`. Minimum valid input: four empty tables (no skills). It
//! refuses a stride other than the record's, and bytes that are not exactly
//! `count * stride`, before allocating; then it allocates one
//! [`SkillRecord`] per row and one `u32` per side-table row, so at most
//! `len / 4` entries for an input of `len` bytes. Truncation, a wrong count or
//! a wrong stride is [`SkillDataError::Shape`]; there are no offsets to
//! follow and no version field. Nothing here panics or logs.
//!
//! Source: field names from GWCA `GameEntities/Skill.h` (identifiers only).

use std::path::Path;
use std::sync::Arc;

use eden_exedata::idiom;

use crate::inventory::naming::ItemTexts;

mod describe;
mod param;
mod record;
pub mod text;

#[cfg(test)]
mod tests;

pub use describe::{
    ATTRIBUTE_LINE, BODY_ATTRIBUTE, DescribeContext, DescribeError, DescriptionKey,
    DescriptionKind, EMPTY_STRING, RANGE_TOP_ATTRIBUTE, RANGE_TOP_TITLE, TITLE_LINE,
    TYPE_BODY_ATTRIBUTE, TYPE_TEXT_MISSING, TYPE_TEXT_NONE, attributed_power_level,
    describe_at_rank, describe_forced, describe_range, encode_skill_description, range_ranks,
    skill_type_text_id,
};
pub use param::{
    BARE_NUMBER, NUMBER_RANGE, PARAM_TOP_RANK, SCALING_CLOSE, SCALING_OPEN, WRAP_LITERAL,
    encode_skill_param, skill_param_value,
};
pub use record::{
    ATTRIBUTE_NONE, EFFECT_COUNT, ParamPair, RECORD_LEN, SkillFlags, SkillRecord, SkillType,
    TITLE_NONE,
};

/// An index into this exe's skill table. 0 is "no skill".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillId(pub u32);

/// The energy table: one `u32` per row.
pub const ENERGY_STRIDE: u32 = 4;
/// The attribute table's row.
pub const ATTRIB_STRIDE: u32 = 0x14;
/// The attribute name's string id within an attribute table row.
pub const ATTRIB_NAME_OFFSET: usize = 8;
/// The attribute's profession id within an attribute table row
/// (the row is `{profession, attribute, name, description, flags}`).
pub const ATTRIB_PROFESSION_OFFSET: usize = 0;
/// The attribute's flags within an attribute table row; bit 0 is
/// [`ATTRIB_FLAG_PRIMARY_ONLY`].
pub const ATTRIB_FLAGS_OFFSET: usize = 0x10;
/// Attribute flag bit 1: only the profession's primary may raise it
/// (Fast Casting, Soul Reaping, …).
pub const ATTRIB_FLAG_PRIMARY_ONLY: u32 = 1;
/// The title table's row.
pub const TITLE_STRIDE: u32 = 0xc;
/// The title name's string id within a title table row.
pub const TITLE_NAME_OFFSET: usize = 8;
/// A skill record's aftercast, `f32` seconds (GWCA `Skill+0x40`).
pub const AFTERCAST_OFFSET: usize = 0x40;

/// One located table as the decoder takes it: its `(count, stride)` and the
/// bytes.
#[derive(Clone, Copy, Debug)]
pub struct RawTable<'a> {
    /// Rows.
    pub count: u32,
    /// Bytes per row.
    pub stride: u32,
    /// `count * stride` bytes.
    pub bytes: &'a [u8],
}

impl<'a> From<&idiom::ConstTable<'a>> for RawTable<'a> {
    fn from(t: &idiom::ConstTable<'a>) -> Self {
        Self {
            count: t.count,
            stride: t.stride,
            bytes: t.bytes,
        }
    }
}

/// Why [`SkillData`] could not be had. Messages are Eden's; none carries
/// bytes from the exe.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SkillDataError {
    /// The game executable would not read or parse.
    #[error("Gw.exe: {0}")]
    Exe(String),
    /// A table was not located by its anchor (`eden_exedata`'s reason).
    #[error("Gw.exe: {0}")]
    NotLocated(String),
    /// A table is not shaped as its decoder reads it.
    #[error("Gw.exe: {table} is not shaped like the table this client reads")]
    Shape {
        /// The array's name.
        table: &'static str,
    },
}

#[derive(Debug, Default)]
struct Tables {
    records: Vec<SkillRecord>,
    /// Each record's `+0x40` aftercast, seconds (GWCA
    /// `Skill::aftercast`; empty on the synthetic path).
    aftercasts: Vec<f32>,
    /// Each record's row as the exe holds it (`/exportskills`
    /// reads the GWCA `Skill` columns Eden's record does not type; empty on
    /// the synthetic path).
    raw: Vec<[u8; RECORD_LEN]>,
    energy: Vec<u32>,
    attrib_names: Vec<u32>,
    /// Per attribute: `(profession, flags)` (empty on the synthetic path).
    attrib_rows: Vec<(u8, u32)>,
    title_names: Vec<u32>,
}

/// The skill tables of one exe. Cheap to clone; [`SkillData::empty`] (the
/// default) has no skills.
#[derive(Clone, Debug, Default)]
pub struct SkillData(Arc<Tables>);

impl SkillData {
    /// Locates and decodes the four tables in the executable at `game_exe`.
    /// Reads the file; no network.
    ///
    /// # Errors
    ///
    /// [`SkillDataError`] naming the step.
    pub fn from_exe(game_exe: &Path) -> Result<Self, SkillDataError> {
        let program = eden_exedata::program::open(game_exe)
            .map_err(|e| SkillDataError::Exe(e.to_string()))?;
        let tables = program
            .skill_tables()
            .map_err(|e| SkillDataError::NotLocated(e.to_string()))?;
        Self::decode(
            (&tables.skill).into(),
            (&tables.energy).into(),
            (&tables.attrib).into(),
            (&tables.title).into(),
        )
    }

    /// The item description's texts: the client's ([`ItemTexts::client`]).
    #[must_use]
    pub fn item_texts(&self) -> &'static ItemTexts {
        ItemTexts::client()
    }

    /// Decodes the four tables (module docs).
    ///
    /// # Errors
    ///
    /// [`SkillDataError::Shape`] naming the first table whose stride or
    /// length is not what its decoder reads.
    pub fn decode(
        skill: RawTable<'_>,
        energy: RawTable<'_>,
        attrib: RawTable<'_>,
        title: RawTable<'_>,
    ) -> Result<Self, SkillDataError> {
        /// The table's rows, if it is exactly `count` rows of `stride`.
        fn rows<'t>(
            t: RawTable<'t>,
            stride: u32,
            table: &'static str,
        ) -> Result<std::slice::ChunksExact<'t, u8>, SkillDataError> {
            let width = usize::try_from(stride).map_err(|_| SkillDataError::Shape { table })?;
            let whole = usize::try_from(t.count)
                .ok()
                .and_then(|c| c.checked_mul(width));
            if t.stride != stride || width == 0 || whole != Some(t.bytes.len()) {
                return Err(SkillDataError::Shape { table });
            }
            Ok(t.bytes.chunks_exact(width))
        }
        let word_at = |row: &[u8], at: usize| {
            row.get(at..)
                .and_then(|r| r.first_chunk::<4>())
                .map_or(0, |b| u32::from_le_bytes(*b))
        };
        let record_stride = u32::try_from(RECORD_LEN).unwrap_or(u32::MAX);
        let records = rows(skill, record_stride, idiom::SKILL_TABLE)?
            .filter_map(|row| row.first_chunk::<RECORD_LEN>().map(SkillRecord::decode))
            .collect();
        let aftercasts = rows(skill, record_stride, idiom::SKILL_TABLE)?
            .map(|row| f32::from_bits(word_at(row, AFTERCAST_OFFSET)))
            .collect();
        let raw = rows(skill, record_stride, idiom::SKILL_TABLE)?
            .filter_map(|row| row.first_chunk::<RECORD_LEN>().copied())
            .collect();
        let energy = rows(energy, ENERGY_STRIDE, idiom::ENERGY_TABLE)?
            .map(|row| word_at(row, 0))
            .collect();
        let attrib_names = rows(attrib, ATTRIB_STRIDE, idiom::ATTRIB_TABLE)?
            .map(|row| word_at(row, ATTRIB_NAME_OFFSET))
            .collect();
        let attrib_rows = rows(attrib, ATTRIB_STRIDE, idiom::ATTRIB_TABLE)?
            .map(|row| {
                let profession = word_at(row, ATTRIB_PROFESSION_OFFSET);
                (
                    u8::try_from(profession).unwrap_or(u8::MAX),
                    word_at(row, ATTRIB_FLAGS_OFFSET),
                )
            })
            .collect();
        let title_names = rows(title, TITLE_STRIDE, idiom::TITLE_TABLE)?
            .map(|row| word_at(row, TITLE_NAME_OFFSET))
            .collect();
        Ok(Self(Arc::new(Tables {
            records,
            aftercasts,
            raw,
            energy,
            attrib_names,
            attrib_rows,
            title_names,
        })))
    }

    /// Already-typed tables: the synthetic path for tests and for UI built
    /// before an exe is at hand. `records[i]` is skill `i`.
    #[must_use]
    pub fn from_parts(
        records: Vec<SkillRecord>,
        energy: Vec<u32>,
        attrib_names: Vec<u32>,
        title_names: Vec<u32>,
    ) -> Self {
        Self(Arc::new(Tables {
            records,
            aftercasts: Vec::new(),
            raw: Vec::new(),
            energy,
            attrib_names,
            attrib_rows: Vec::new(),
            title_names,
        }))
    }

    /// (tests): [`Self::from_parts`] with the attribute table's
    /// `(profession, flags)` rows, attribute `i` at row `i`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_attribute_rows(records: Vec<SkillRecord>, rows: Vec<(u8, u32)>) -> Self {
        Self(Arc::new(Tables {
            records,
            aftercasts: Vec::new(),
            raw: Vec::new(),
            energy: Vec::new(),
            attrib_names: Vec::new(),
            attrib_rows: rows,
            title_names: Vec::new(),
        }))
    }

    /// No exe: no skills.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The skill table's row count in this exe.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.records.len()
    }

    /// Whether there are no skills.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.records.is_empty()
    }

    /// Skill `id`; `None` past the end.
    #[must_use]
    pub fn get(&self, id: SkillId) -> Option<&SkillRecord> {
        self.0.records.get(usize::try_from(id.0).ok()?)
    }

    /// Skill `id`'s aftercast, seconds (`+0x40`, GWCA `Skill::aftercast`);
    /// `None` past the end or on the synthetic path.
    #[must_use]
    pub fn aftercast(&self, id: SkillId) -> Option<f32> {
        self.0.aftercasts.get(usize::try_from(id.0).ok()?).copied()
    }

    /// Skill `id`'s row as the exe holds it ([`RECORD_LEN`]
    /// bytes, GWCA `Skill`'s layout); `None` past the end or on the
    /// synthetic path.
    #[must_use]
    pub fn raw_row(&self, id: SkillId) -> Option<&[u8; RECORD_LEN]> {
        self.0.raw.get(usize::try_from(id.0).ok()?)
    }

    /// The energy table's entry at `record.energy_index`: the energy cost.
    #[must_use]
    pub fn energy_cost(&self, id: SkillId) -> Option<u32> {
        let index = self.get(id)?.energy_index;
        self.0.energy.get(usize::from(index)).copied()
    }

    /// The attribute name's string id.
    #[must_use]
    pub fn attribute_name_id(&self, attribute: u8) -> Option<u32> {
        self.0.attrib_names.get(usize::from(attribute)).copied()
    }

    /// The attribute's profession; `None` past the table (or on the synthetic
    /// path).
    #[must_use]
    pub fn attribute_profession(&self, attribute: u8) -> Option<u8> {
        self.0
            .attrib_rows
            .get(usize::from(attribute))
            .map(|&(p, _)| p)
    }

    /// The attribute's flags ([`ATTRIB_FLAG_PRIMARY_ONLY`]).
    #[must_use]
    pub fn attribute_flags(&self, attribute: u8) -> Option<u32> {
        self.0
            .attrib_rows
            .get(usize::from(attribute))
            .map(|&(_, f)| f)
    }

    /// The profession's attributes in table order (Assumed: the client's order
    /// within a profession is the table's).
    pub fn attributes_of(&self, profession: u8) -> impl Iterator<Item = u8> + '_ {
        (0u8..)
            .zip(&self.0.attrib_rows)
            .filter(move |(_, (p, _))| *p == profession)
            .map(|(i, _)| i)
    }

    /// The title name's string id.
    #[must_use]
    pub fn title_name_id(&self, title: u8) -> Option<u32> {
        self.0.title_names.get(usize::from(title)).copied()
    }

    /// The skill's icon file id: the tame-content one when `tame` and present;
    /// the HD one when `hd_ui` and present, over the tame one.
    #[must_use]
    pub fn icon_file_id(&self, id: SkillId, hd_ui: bool, tame: bool) -> Option<u32> {
        let rec = self.get(id)?;
        let mut icon = rec.icon_file_id;
        if tame && rec.icon_file_id_tame != 0 {
            icon = rec.icon_file_id_tame;
        }
        if hd_ui && rec.icon_file_id_hd != 0 {
            icon = rec.icon_file_id_hd;
        }
        Some(icon)
    }
}
