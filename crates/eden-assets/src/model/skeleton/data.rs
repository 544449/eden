//! [`SkeletonData`]: one skeleton chunk parsed once and owned.
//!
//! A [`Skeleton`] borrows the chunk it was parsed from, so a caller that
//! keeps the chunk but not the parse reads every table again on each pose. This
//! holds the chunk (shared, not copied) beside the parse's decoded tables
//! and the **offsets** of every slice the parse borrowed, so
//! [`SkeletonData::skeleton`] hands out the same [`Skeleton`] without
//! walking the chunk again: the sequence and action-point tables are lent,
//! the bone records rebuilt from their offsets on first use (one `Vec`, no
//! reads; a caller of the header fields alone never builds it).

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::{ActionPoint, PayloadEnd, Sequence, Skeleton, SkeletonError, Transform, TransformList};

/// One bone record with its keyframe blob as an offset into the chunk.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct TransformAt {
    rest: [f32; 3],
    flags: u32,
    counts: [u16; 3],
    tracks: Range<usize>,
}

/// `table`'s records with their keys' bytes in `chunk`.
pub(super) fn resolve<'a>(table: &'a [TransformAt], chunk: &'a [u8]) -> Vec<Transform<'a>> {
    table
        .iter()
        .map(|t| Transform {
            rest: t.rest,
            flags: t.flags,
            counts: t.counts,
            tracks: chunk.get(t.tracks.clone()).unwrap_or(&[]),
        })
        .collect()
}

/// A parsed skeleton that owns what it holds: the chunk (an `Arc`) and the
/// decoded tables. Parse once per model file, then pose from
/// [`SkeletonData::skeleton`].
#[derive(Clone, PartialEq, Debug)]
pub struct SkeletonData {
    chunk: Arc<[u8]>,
    flags: u32,
    sequence_count: u32,
    action_point_count: u32,
    action_points: Vec<ActionPoint>,
    lod_band_count: u32,
    event_count: u16,
    final_stack_depth: u8,
    transforms: Vec<TransformAt>,
    sequences: Option<Vec<Sequence>>,
    payload_end: PayloadEnd,
    vis_track_count: u32,
    vis_track_bytes: Range<usize>,
    event_raw: Range<usize>,
    event_tags: Range<usize>,
    sound_extras: Range<usize>,
    placed_sounds: Range<usize>,
    deformers: Range<usize>,
    class_flags: u32,
    preferred_link_point: u32,
    preferred_link_scale: f32,
    /// The parse's parent table, lent to each pose.
    parents: Option<Vec<Option<u32>>>,
}

/// Where `sub` (a slice the parse took out of `chunk`) sits in `chunk`.
/// An empty slice keeps its position when it has one (a keyless bone's
/// blob); the parse's default `&[]` points nowhere in the chunk and is `0..0`.
fn range_in(chunk: &[u8], sub: &[u8]) -> Range<usize> {
    let start = sub.as_ptr().addr().wrapping_sub(chunk.as_ptr().addr());
    let end = start.saturating_add(sub.len());
    if end > chunk.len() {
        // Every non-empty slice `Skeleton::parse` keeps is a window of its
        // input, so only a default `&[]` lands here.
        debug_assert!(sub.is_empty(), "a skeleton slice outside its chunk");
        return 0..0;
    }
    start..end
}

impl SkeletonData {
    /// [`Skeleton::parse`] of `chunk`, kept.
    ///
    /// # Errors
    ///
    /// As [`Skeleton::parse`].
    pub fn parse(chunk: Arc<[u8]>) -> Result<Self, SkeletonError> {
        let parsed = Skeleton::parse(&chunk)?;
        let at = |sub: &[u8]| range_in(&chunk, sub);
        let transforms = parsed
            .transforms
            .iter()
            .map(|t| TransformAt {
                rest: t.rest,
                flags: t.flags,
                counts: t.counts,
                tracks: at(t.tracks),
            })
            .collect();
        let data = Self {
            flags: parsed.flags,
            sequence_count: parsed.sequence_count,
            action_point_count: parsed.action_point_count,
            action_points: parsed.action_points.into_owned(),
            lod_band_count: parsed.lod_band_count,
            event_count: parsed.event_count,
            final_stack_depth: parsed.final_stack_depth,
            transforms,
            sequences: parsed.sequences.map(Cow::into_owned),
            payload_end: parsed.payload_end,
            vis_track_count: parsed.vis_track_count,
            vis_track_bytes: at(parsed.vis_track_bytes),
            event_raw: at(parsed.event_raw),
            event_tags: at(parsed.event_tags),
            sound_extras: at(parsed.sound_extras),
            placed_sounds: at(parsed.placed_sounds),
            deformers: at(parsed.deformers),
            class_flags: parsed.class_flags,
            preferred_link_point: parsed.preferred_link_point,
            preferred_link_scale: parsed.preferred_link_scale,
            parents: parsed.parent_table.map(Cow::into_owned),
            chunk,
        };
        Ok(data)
    }

    /// The chunk this was parsed from.
    #[must_use]
    pub fn chunk(&self) -> &Arc<[u8]> {
        &self.chunk
    }

    /// The parse, as [`Skeleton::parse`] returns it, without reading the
    /// chunk again.
    #[must_use]
    pub fn skeleton(&self) -> Skeleton<'_> {
        let bytes = |range: &Range<usize>| self.chunk.get(range.clone()).unwrap_or(&[]);
        Skeleton {
            flags: self.flags,
            sequence_count: self.sequence_count,
            action_point_count: self.action_point_count,
            action_points: Cow::Borrowed(&self.action_points),
            lod_band_count: self.lod_band_count,
            event_count: self.event_count,
            final_stack_depth: self.final_stack_depth,
            transforms: TransformList::lazy(&self.transforms, &self.chunk),
            sequences: self.sequences.as_deref().map(Cow::Borrowed),
            payload_end: self.payload_end,
            vis_track_count: self.vis_track_count,
            vis_track_bytes: bytes(&self.vis_track_bytes),
            event_raw: bytes(&self.event_raw),
            event_tags: bytes(&self.event_tags),
            sound_extras: bytes(&self.sound_extras),
            placed_sounds: bytes(&self.placed_sounds),
            deformers: bytes(&self.deformers),
            class_flags: self.class_flags,
            preferred_link_point: self.preferred_link_point,
            preferred_link_scale: self.preferred_link_scale,
            parent_table: self.parents.as_deref().map(Cow::Borrowed),
        }
    }
}
