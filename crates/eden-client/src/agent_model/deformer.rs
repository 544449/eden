//! The model deformers, which drive a cutscene speaker's lip sync and the
//! cinematic statements 55–58 (adding, removing and updating a deformer).
//!
//! **What a deformer is**: a model sequence (found by id, the first of the
//! sorted table, as the sequence set does), the transforms its skeleton's
//! deformer record lists ([`eden_assets::model::DeformerRecord`]), a time on
//! that sequence and a weight. It never touches vertices: the model's geometry
//! animate poses each listed transform with the double animate `(current clip
//! at its time, deformer sequence at the deformer's time, weight)` **instead
//! of** the transform's normal pass (so no cross-fade on it), on the skeleton
//! that holds the deformer sequence's keys (an additional file's or the
//! model's).
//!
//! | here | the client |
//! |---|---|
//! | [`Deformers::add`] | adding a deformer: an entry already on this sequence takes the new flags (and, without flag `0x10`, the sequence's start time) and nothing is added; else one entry per listed transform `{flags, time = start, seq, id − 1, weight clamped to [0, 1]}`, then the array sorted by transform |
//! | [`Deformers::remove`] | removing `(id)`: every entry on the sequence |
//! | [`Deformers::offset`] | setting the offset `(id, f)`: `f` clamped to `[0, 1]`, time `= start + (int)(f · (float)(end − start))` on every entry of the sequence |
//! | [`Deformers::advance`] | advancing time: each entry advances as an instance sequence; one that answers `0` (a finished one-shot) is removed |
//! | [`Deformers::apply`] | the deformer branch of animating the geometry |
//! | [`CHAR_DEFORMER_FROZEN`], [`CHAR_DEFORMER_RUNS`] | adding `(id, int f)` on the view: adds `(model, id, 1.0, f ? 4 : 0xc)` to the model |
//! | [`LIP_SYNC_DEFORMER`] | starting lip sync: adds `(model, 0x339ec012, 1.0, 0)`; while the voice plays, sets the offset `(model, 0x339ec012, min(lip sync, 1))`, then removes it |
//!
//! **Where Eden differs** (recorded): two deformers on one transform each
//! push their own double animate onto the client's stack; Eden's pose takes
//! one sample per transform, so the later entry wins. A deformer sequence
//! with an empty or malformed window is not added (the client adds it and
//! the time advance drops it a frame later). The sort is stable (the client's
//! is a quicksort; entries on distinct transforms order the same).

use eden_assets::model::{LocalSample, SequencePlayback, SequenceTable, Skeleton};

use super::blend::blend_sample;

/// The lip sync deformer's sequence id.
pub const LIP_SYNC_DEFORMER: u32 = 0x339e_c012;
/// The lip sync deformer's flags (added as `(…, 1.0, 0)`).
pub const LIP_SYNC_FLAGS: u32 = 0;
/// Every character deformer's weight (`1.0`).
pub const CHAR_DEFORMER_WEIGHT: f32 = 1.0;
/// The view's deformer add `(id, 0)` (statement 55): one-shot and frozen.
pub const CHAR_DEFORMER_FROZEN: u32 = 0xc;
/// The view's deformer add `(id, 1)` (statement 58): a one-shot that runs.
pub const CHAR_DEFORMER_RUNS: u32 = 0x4;
/// Deformer flag `0x10`: a re-add keeps the entries' time.
pub const DEFORMER_FLAG_KEEP_TIME: u32 = 0x10;

/// One `InstanceDeformer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceDeformer {
    /// The instance sequence flags the sequence time advance reads.
    pub flags: u32,
    /// The time on the deformer sequence.
    pub play: SequencePlayback,
    /// The deformer sequence's index in the model's table.
    pub sequence: u32,
    /// The transform, 0-based.
    pub transform: usize,
    /// The double animate's weight.
    pub weight: f32,
}

/// A model's deformers, sorted by transform.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deformers {
    entries: Vec<InstanceDeformer>,
}

/// The first sequence of id `id` in `skeleton`'s sorted table, by index
/// (the lower bound that adding, removing and setting an offset take, then
/// their id check).
#[must_use]
pub fn sequence_by_id(skeleton: &Skeleton<'_>, id: u32) -> Option<u32> {
    let SequenceTable::Decoded(table) = skeleton.sequence_table() else {
        return None;
    };
    let at = table.partition_point(|s| s.id() < id);
    table
        .get(at)
        .filter(|s| s.id() == id)
        .and_then(|_| u32::try_from(at).ok())
}

impl Deformers {
    /// No deformer.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries, sorted by transform.
    #[must_use]
    pub fn entries(&self) -> &[InstanceDeformer] {
        &self.entries
    }

    /// Adds a deformer: sequence `sequence` of `own` (the model's table), its
    /// record read from `holder` (the skeleton its keys live in,
    /// `AgentModel::skeleton_for`). `false` when nothing changed (no such
    /// sequence, no record).
    pub fn add(
        &mut self,
        own: &Skeleton<'_>,
        holder: &Skeleton<'_>,
        sequence: u32,
        weight: f32,
        flags: u32,
    ) -> bool {
        let Some(seq) = own.sequence(sequence) else {
            return false;
        };
        let mut found = false;
        for e in self.entries.iter_mut().filter(|e| e.sequence == sequence) {
            e.flags = flags;
            if flags & DEFORMER_FLAG_KEEP_TIME == 0 {
                e.play.set_tick(seq.start());
            }
            found = true;
        }
        if found {
            return true;
        }
        let Some(record) = holder.deformer(seq.id(), 0) else {
            tracing::debug!(
                id = seq.id(),
                "deformer: the model has no deformers for the sequence"
            );
            return false;
        };
        // Adding sets the time to the sequence's start whatever the flags.
        let Some(play) = SequencePlayback::start_additional(seq, 0) else {
            return false;
        };
        let weight = weight.clamp(0.0, 1.0);
        for id in record.transforms {
            let Some(transform) = id.checked_sub(1).and_then(|i| usize::try_from(i).ok()) else {
                continue;
            };
            self.entries.push(InstanceDeformer {
                flags,
                play,
                sequence,
                transform,
                weight,
            });
        }
        self.entries.sort_by_key(|e| e.transform);
        true
    }

    /// Removes every entry on `sequence`.
    pub fn remove(&mut self, sequence: u32) {
        self.entries.retain(|e| e.sequence != sequence);
    }

    /// Sets every entry on `sequence` to `offset` of its window (`offset`
    /// clamped to `[0, 1]`; `f32` product, truncated).
    pub fn offset(&mut self, sequence: u32, offset: f32) {
        let f = offset.clamp(0.0, 1.0);
        for e in self.entries.iter_mut().filter(|e| e.sequence == sequence) {
            let (start, end) = e.play.window();
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "the client's (float) span and (int) product"
            )]
            let into = (f * end.wrapping_sub(start) as f32) as i32;
            e.play.set_tick(start.wrapping_add(into));
        }
    }

    /// The time advance's deformer loop by `ticks`: a finished one-shot is
    /// removed.
    pub fn advance(&mut self, ticks: i32) {
        self.entries.retain_mut(|e| !e.play.advance(ticks, e.flags));
    }

    /// The geometry animate's deformer branch over `samples` (one per transform
    /// of `current`, already the normal pass's): each listed transform is
    /// the double animate `(current clip at tick, the deformer's skeleton at its
    /// time, weight)`. `skeleton_of(sequence)` is the skeleton that sequence's
    /// keys live in.
    pub fn apply<'s, F>(
        &self,
        samples: &mut [LocalSample],
        current: &Skeleton<'_>,
        tick: i32,
        skeleton_of: F,
    ) where
        F: Fn(u32) -> Option<Skeleton<'s>>,
    {
        for e in &self.entries {
            let (Some(t), Some(out)) = (
                current.transforms().get(e.transform),
                samples.get_mut(e.transform),
            ) else {
                continue;
            };
            let a = LocalSample::at_tick(t, tick);
            let at = e.play.tick();
            let (b, rotates, scales) = skeleton_of(e.sequence)
                .and_then(|s| {
                    s.transforms().get(e.transform).map(|u| {
                        (
                            LocalSample::at_tick(u, at),
                            !u.rotation().is_empty(),
                            !u.scale().is_empty(),
                        )
                    })
                })
                .unwrap_or_else(|| {
                    (
                        LocalSample::at_tick(t, at),
                        !t.rotation().is_empty(),
                        !t.scale().is_empty(),
                    )
                });
            *out = blend_sample(
                &a,
                &b,
                e.weight,
                rotates || !t.rotation().is_empty(),
                scales || !t.scale().is_empty(),
            );
        }
    }
}

#[cfg(test)]
mod tests;
