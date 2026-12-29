//! A model's lightning records: the `hdr[0x08] & 0x80` section of a runtime
//! `0x0FA0` chunk ([`super::chunk`]'s `TABLE_30`), `hdr[0x52]` records of
//! `0x30`, then every record's sources (`0x18` each) and targets (`0x10` each)
//! as two runs.
//!
//! # Parsing
//!
//! Minimum input: a chunk whose header sets no `0x80` flag (no records).
//! Allocation is bounded by the chunk: each run is `bounded_count`-checked
//! against its stride first. Truncation is [`LightningRecordError`].

use eden_core::{Cursor, CursorError};

use super::chunk::{
    SECTION_FLAG_TABLE_2E, SECTION_FLAG_TABLE_30, TABLE_30_COUNT_OFFSET, TABLE_30_STRIDE,
    walk_table_2e,
};
use crate::material::MaterialSection;

/// Bytes of one source record.
const SOURCE_LEN: usize = 0x18;
/// Bytes of one target record.
const TARGET_LEN: usize = 0x10;
/// Record `+0x00` bit 2: add each bolt's own random to its U
/// (`flags >> 2 & 1`).
pub const LIGHTNING_RANDOM_U: u32 = 0x4;
/// The most ribbon segments a record may ask for per bolt; every retail
/// record asks for at most 40. Each bolt holds `segments + 2` offsets.
pub const MAX_SEGMENTS: u32 = 256;
/// The shortest non-zero source period accepted, in seconds; the shortest
/// retail period is 0.001 s. A smaller one spawns without end.
pub const MIN_PERIOD: f32 = 1.0e-4;

/// Why the records will not read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LightningRecordError {
    /// The material area will not parse, so the section cannot be found.
    #[error("the material area will not parse")]
    Materials,
    /// The cloth table before it will not walk.
    #[error("the cloth table will not walk")]
    Cloths,
    /// A record's segment count is past [`MAX_SEGMENTS`].
    #[error("lightning segments {0} exceed {MAX_SEGMENTS}")]
    Segments(u32),
    /// A source period (its `f32` bits) is neither 0 nor a finite value of at
    /// least [`MIN_PERIOD`].
    #[error("lightning source period {} is not 0 or at least {MIN_PERIOD} s", f32::from_bits(*.0))]
    Period(u32),
    /// A short read.
    #[error(transparent)]
    Cursor(#[from] CursorError),
}

/// An endpoint's spread (the client's range: `min`, then the span).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct EndpointRange {
    /// The smallest offset.
    pub min: f32,
    /// `max - min`.
    pub span: f32,
}

/// A bolt source.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LightningSource {
    /// `+0x00`: the action point it sits on.
    pub action_point: u32,
    /// `+0x04`: endpoint shape as stored (`< 3`, else 0: the identity
    /// table).
    pub shape: u32,
    /// `+0x08`: seconds between bolts.
    pub period: f32,
    /// `+0x0C`: the endpoint spread.
    pub range: EndpointRange,
    /// `+0x14`: the targets it may strike, a bit each.
    pub target_mask: u32,
}

/// A bolt target.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LightningTarget {
    /// `+0x00`: the action point it sits on.
    pub action_point: u32,
    /// `+0x04`: endpoint shape as stored.
    pub shape: u32,
    /// `+0x08`: the endpoint spread.
    pub range: EndpointRange,
}

/// What creating one lightning takes.
#[derive(Clone, PartialEq, Debug)]
pub struct LightningRecord {
    /// `+0x00`: flags ([`LIGHTNING_RANDOM_U`]; bits 0/1 pick the instance's
    /// override positions, not modelled).
    pub flags: u32,
    /// `+0x04`: the material (layered then binary), its draw and colour ramp.
    pub material_index: u32,
    /// `+0x08`: the bolt lifetime, `(min, max)` seconds.
    pub lifetime: (f32, f32),
    /// `+0x10`: re-jitters per second.
    pub jitter_hz: f32,
    /// `+0x14`: ribbon segments per bolt.
    pub segments: u32,
    /// `+0x18`: U scrolls per second.
    pub u_scroll_hz: f32,
    /// `+0x1C`: object units per U repeat.
    pub u_tile: f32,
    /// `+0x20`: the ribbon's half width.
    pub half_width: f32,
    /// `+0x24`: the midpoint displacement amplitude.
    pub amplitude: f32,
    /// The `+0x28` sources, from the source run.
    pub sources: Vec<LightningSource>,
    /// The `+0x2C` targets, from the target run.
    pub targets: Vec<LightningTarget>,
}

/// The lightning records of runtime geometry chunk `chunk` (whose `0x0FA5`
/// table has `texture_name_count` entries); empty without the section.
///
/// # Errors
///
/// Any [`LightningRecordError`].
pub fn lightning_records(
    chunk: &[u8],
    texture_name_count: u32,
) -> Result<Vec<LightningRecord>, LightningRecordError> {
    let materials = MaterialSection::parse(chunk, texture_name_count)
        .map_err(|_| LightningRecordError::Materials)?;
    let flags = materials.header.section_flags;
    if flags & SECTION_FLAG_TABLE_30 == 0 {
        return Ok(Vec::new());
    }
    let mut cur = Cursor::new(chunk).at(materials.consumed_bytes)?;
    if flags & SECTION_FLAG_TABLE_2E != 0 {
        walk_table_2e(&mut cur).map_err(|_| LightningRecordError::Cloths)?;
    }
    let count = usize::from(Cursor::new(chunk).at(TABLE_30_COUNT_OFFSET)?.u16_le()?);
    let _ = cur.bounded_count(count, TABLE_30_STRIDE)?;
    let mut records = (0..count)
        .map(|_| record(&mut Cursor::new(cur.take(TABLE_30_STRIDE)?)))
        .collect::<Result<Vec<_>, LightningRecordError>>()?;
    for (record, sources, _) in &mut records {
        let n = cur.bounded_count(*sources, SOURCE_LEN)?;
        record.sources = (0..n)
            .map(|_| source(&mut cur))
            .collect::<Result<_, LightningRecordError>>()?;
    }
    for (record, _, targets) in &mut records {
        let n = cur.bounded_count(*targets, TARGET_LEN)?;
        record.targets = (0..n)
            .map(|_| target(&mut cur))
            .collect::<Result<_, CursorError>>()?;
    }
    Ok(records.into_iter().map(|(record, _, _)| record).collect())
}

/// The fixed record, its endpoint runs empty, and its source and target
/// counts (`+0x28`, `+0x2C`).
fn record(cur: &mut Cursor<'_>) -> Result<(LightningRecord, usize, usize), LightningRecordError> {
    let flags = cur.u32_le()?;
    let material_index = cur.u32_le()?;
    let lifetime = (cur.f32_le()?, cur.f32_le()?);
    let jitter_hz = cur.f32_le()?;
    let segments = cur.u32_le()?;
    if segments > MAX_SEGMENTS {
        return Err(LightningRecordError::Segments(segments));
    }
    let u_scroll_hz = cur.f32_le()?;
    let u_tile = cur.f32_le()?;
    let half_width = cur.f32_le()?;
    let amplitude = cur.f32_le()?;
    let sources = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let targets = usize::try_from(cur.u32_le()?).unwrap_or(usize::MAX);
    let record = LightningRecord {
        flags,
        material_index,
        lifetime,
        jitter_hz,
        segments,
        u_scroll_hz,
        u_tile,
        half_width,
        amplitude,
        sources: Vec::new(),
        targets: Vec::new(),
    };
    Ok((record, sources, targets))
}

fn range(cur: &mut Cursor<'_>) -> Result<EndpointRange, CursorError> {
    Ok(EndpointRange {
        min: cur.f32_le()?,
        span: cur.f32_le()?,
    })
}

fn source(cur: &mut Cursor<'_>) -> Result<LightningSource, LightningRecordError> {
    let action_point = cur.u32_le()?;
    let shape = cur.u32_le()?;
    let period = cur.f32_le()?;
    // 0 never fires; anything else must be a real interval, or one frame
    // spawns without end.
    if !(period == 0.0 || (period.is_finite() && period >= MIN_PERIOD)) {
        return Err(LightningRecordError::Period(period.to_bits()));
    }
    Ok(LightningSource {
        action_point,
        shape,
        period,
        range: range(cur)?,
        target_mask: cur.u32_le()?,
    })
}

fn target(cur: &mut Cursor<'_>) -> Result<LightningTarget, CursorError> {
    Ok(LightningTarget {
        action_point: cur.u32_le()?,
        shape: cur.u32_le()?,
        range: range(cur)?,
    })
}

#[cfg(test)]
mod tests {
    use eden_core::Cursor;

    use super::{MAX_SEGMENTS, MIN_PERIOD, SOURCE_LEN, record, source};
    use crate::model::chunk::TABLE_30_STRIDE;

    /// A `0x30` record with `segments` and every other field zero.
    fn record_bytes(segments: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; TABLE_30_STRIDE];
        bytes[0x14..0x18].copy_from_slice(&segments.to_le_bytes());
        bytes
    }

    /// A `0x18` source with `period` and every other field zero.
    fn source_bytes(period: f32) -> Vec<u8> {
        let mut bytes = vec![0u8; SOURCE_LEN];
        bytes[0x08..0x0C].copy_from_slice(&period.to_le_bytes());
        bytes
    }

    /// A segment count past [`MAX_SEGMENTS`] is refused; the largest
    /// accepted one reads. **Fails if** the count is taken as is (a bolt
    /// then allocates `u32::MAX + 2` offsets).
    #[test]
    fn a_record_with_too_many_segments_is_refused() {
        let read = |segments| record(&mut Cursor::new(&record_bytes(segments)));
        assert!(read(u32::MAX).is_err(), "u32::MAX segments");
        assert!(read(MAX_SEGMENTS + 1).is_err());
        assert_eq!(
            read(MAX_SEGMENTS).map(|r| r.0.segments).ok(),
            Some(MAX_SEGMENTS)
        );
    }

    /// A source period that is tiny, negative or not finite is refused;
    /// zero (never fires), [`MIN_PERIOD`] and the shortest retail period
    /// read. **Fails if** the period is taken as is (a period of `1e-30`
    /// spawns forever in one frame).
    #[test]
    fn a_source_with_a_tiny_or_non_finite_period_is_refused() {
        let read = |period| source(&mut Cursor::new(&source_bytes(period)));
        for bad in [1.0e-30, -1.0, f32::NAN, f32::INFINITY, MIN_PERIOD / 2.0] {
            assert!(read(bad).is_err(), "period {bad}");
        }
        for good in [0.0, MIN_PERIOD, 0.001, 0.25] {
            assert_eq!(
                read(good).map(|s| s.period).ok(),
                Some(good),
                "period {good}"
            );
        }
    }
}
