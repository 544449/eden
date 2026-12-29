//! Choosing a face's files for a language, size step and face index, the way
//! the client's font select does.
//!
//! Three rules:
//!
//! 1. A language with no registered rows falls back to language 0.
//! 2. The size step clamps to `0 ..= last authored step`; a step past the last
//!    returns the last step's files **and** an extra geometric scale of
//!    `1 + 0.15 × (step − last)`.
//! 3. The face index clamps to the last registered face, then walks **down**
//!    to one that is registered; if none is, the client builds the embedded
//!    system font.
//!
//! **The size step is an input.** The client sums three values into it — interface size level +
//! text-scale adjust + DPI step. Level −1 (Small) clamps to step 0, so it keeps Normal's glyphs.
//! How Eden's UI scale maps onto the three is decided elsewhere.
//!
//! The client's table is [`FontTable::client`]; a table of other records
//! resolves the same way.

use std::collections::BTreeMap;

/// Glyph ranges per record.
pub const RANGE_COUNT: usize = 13;

/// Extra scale per size step past the last authored one.
pub const OVERFLOW_SCALE_PER_STEP: f32 = 0.15;

/// One font-table row: the files of one `(language, size step, face)`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FontRecord {
    /// Language value.
    pub language: u32,
    /// Size step.
    pub size_step: u32,
    /// Face index.
    pub face: u32,
    /// `extents.x`, `extents.y`; `y` is the cell height.
    pub extents: [u32; 2],
    /// One archive file id per [`GLYPH_RANGES`](super::GLYPH_RANGES) entry,
    /// `None` where the face does not cover the range.
    pub files: [Option<u32>; RANGE_COUNT],
}

/// What [`FontTable::select`] resolved to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FontSelection {
    /// A registered record. Its `language`, `size_step` and `face` are the
    /// resolved ones, which may differ from the request.
    Face {
        /// The record to load.
        record: FontRecord,
        /// Magnification past the authored sizes; `1.0` within them.
        extra_scale: f32,
    },
    /// Nothing resolved: the client builds the embedded ASCII font
    /// with extents `0xe`.
    System {
        /// The resolver's scale, which the client applies to the system font
        /// as well. It is `1.0` whenever
        /// no language resolved.
        extra_scale: f32,
    },
}

impl FontSelection {
    /// The magnification a renderer applies to every glyph quad.
    pub const fn extra_scale(&self) -> f32 {
        match self {
            Self::Face { extra_scale, .. } | Self::System { extra_scale } => *extra_scale,
        }
    }

    /// The record, unless this is the system font.
    pub const fn record(&self) -> Option<&FontRecord> {
        match self {
            Self::Face { record, .. } => Some(record),
            Self::System { .. } => None,
        }
    }
}

/// A second record for a `(language, size step, face)` already present.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, thiserror::Error)]
#[error("two font records for language {language}, size step {size_step}, face {face}")]
pub struct DuplicateFontRecord {
    /// Language.
    pub language: u32,
    /// Size step.
    pub size_step: u32,
    /// Face.
    pub face: u32,
}

/// The registered records, indexed as the client's nested arrays are.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FontTable {
    records: BTreeMap<(u32, u32, u32), FontRecord>,
}

impl FontTable {
    /// Registers `records`.
    ///
    /// Allocation is one map entry per record, whatever the index values: the
    /// client's arrays grow to `index + 1` and zero the gap, and the counts
    /// below reproduce that without materializing the gap.
    ///
    /// # Errors
    ///
    /// [`DuplicateFontRecord`] if two records share an index. The retail font table
    /// has none.
    pub fn new(records: impl IntoIterator<Item = FontRecord>) -> Result<Self, DuplicateFontRecord> {
        let mut map = BTreeMap::new();
        for r in records {
            let key = (r.language, r.size_step, r.face);
            if map.insert(key, r).is_some() {
                return Err(DuplicateFontRecord {
                    language: r.language,
                    size_step: r.size_step,
                    face: r.face,
                });
            }
        }
        Ok(Self { records: map })
    }

    /// The client's font table: 200 records, five languages.
    #[must_use]
    pub fn client() -> Self {
        let records = super::client_table::client_records()
            .map(|r| ((r.language, r.size_step, r.face), r))
            .collect();
        Self { records }
    }

    /// The record at exactly this index, if registered.
    pub fn get(&self, language: u32, size_step: u32, face: u32) -> Option<&FontRecord> {
        self.records.get(&(language, size_step, face))
    }

    /// The file of glyph range `range` for a `record` that names none, and
    /// the cell height it was drawn for: of the records that have one, that
    /// of the nearest cell height, `record`'s own language first on a tie.
    /// Eden's addition: the client draws such letters blank.
    #[must_use]
    pub fn stand_in(&self, record: &FontRecord, range: usize) -> Option<(u32, u32)> {
        let height = record.extents[1];
        self.records
            .values()
            .filter_map(|r| Some((r, (*r.files.get(range)?)?)))
            .min_by_key(|(r, _)| {
                let far = r.extents[1].abs_diff(height);
                (far, r.language != record.language)
            })
            .map(|(r, file)| (file, r.extents[1]))
    }

    /// Resolves a request as the client's font select does.
    ///
    /// `size_step` is the client's summed scale input and may be negative.
    pub fn select(&self, language: u32, size_step: i32, face: u32) -> FontSelection {
        // A language with no rows falls back to 0; if 0 has none either (or
        // nothing is registered) the resolver returns null, scale still 1.
        let resolved = self
            .last_step(language)
            .map(|last| (language, last))
            .or_else(|| self.last_step(0).map(|last| (0, last)));
        let Some((language, last)) = resolved else {
            return FontSelection::System { extra_scale: 1.0 };
        };
        let requested = u32::try_from(size_step.max(0)).unwrap_or(0);
        let (step, extra_scale) = if requested > last {
            let overflow = u16::try_from(requested.saturating_sub(last)).unwrap_or(u16::MAX);
            (last, 1.0 + f32::from(overflow) * OVERFLOW_SCALE_PER_STEP)
        } else {
            (requested, 1.0)
        };

        // Clamp to `count - 1`, then walk down while unregistered. Both amount
        // to the highest registered face at or below `face`, which one range
        // query finds, so a sparse table cannot make the walk long.
        self.records
            .range((language, step, 0)..=(language, step, face))
            .next_back()
            .map_or(FontSelection::System { extra_scale }, |(_, record)| {
                FontSelection::Face {
                    record: *record,
                    extra_scale,
                }
            })
    }

    /// The highest registered step of `language` or `None` for a language with
    /// no rows.
    fn last_step(&self, language: u32) -> Option<u32> {
        self.records
            .range((language, 0, 0)..=(language, u32::MAX, u32::MAX))
            .next_back()
            .map(|(&(_, step, _), _)| step)
    }
}
