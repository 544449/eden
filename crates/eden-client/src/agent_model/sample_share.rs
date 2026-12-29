//! Shared samples (sharing pays only when many agents use one model): one
//! frame's local samples (`LocalSample::at_tick` per transform, two thirds of a
//! pose's evaluation) shared by every agent that poses the same animation
//! source at the same tick, whatever its model. The samples do not read the
//! placement, so the world pose each agent composes from them under its own
//! root is bit-identical to its own evaluation (`Pose::from_samples_viewed` is
//! `Pose::at_tick_viewed`'s compose). Keyed by the source's bytes (two models
//! whose files are byte-equal share one id), the tick; a cross-fade evaluates
//! alone. 39-45 % of the Kamadan-100 crowd's agents share a key a frame.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use eden_assets::model::{LocalSample, Pose};

use super::sequences::AgentAnimator;
use super::{AgentModel, Placement};

/// Shards of the frame's table (lock contention between the workers).
const SHARDS: usize = 16;

/// Each model's animation sources' shared ids, kept while the models stand.
#[derive(Debug, Default)]
pub struct SampleIds {
    /// Per model (scene index), per source `k`, the shared id; `None` for a
    /// model not loaded when last read.
    ids: Vec<Option<Vec<Option<u32>>>>,
    /// A source's fingerprint -> the ids with it and a model / source that
    /// carries the bytes (to compare a new one byte for byte).
    prints: HashMap<u64, Vec<(u32, usize, usize)>>,
    next: u32,
}

impl SampleIds {
    /// This frame's table, the ids brought up to date for `models`.
    pub(super) fn frame(
        &mut self,
        models: &[(super::ModelKey, Option<AgentModel>)],
    ) -> Arc<FrameSamples> {
        if self.ids.len() > models.len() {
            *self = Self::default();
        }
        self.ids.resize(models.len(), None);
        for index in 0..models.len() {
            let Some((_, Some(model))) = models.get(index) else {
                continue;
            };
            if self.ids.get(index).is_some_and(Option::is_some) {
                continue;
            }
            let ids = (0..model.animation_sources())
                .map(|k| self.id_of(models, index, k))
                .collect();
            if let Some(slot) = self.ids.get_mut(index) {
                *slot = Some(ids);
            }
        }
        Arc::new(FrameSamples {
            ids: self.ids.clone(),
            shards: std::array::from_fn(|_| Mutex::new(HashMap::new())),
        })
    }

    /// The id of model `index`'s source `k`: an earlier source with the same
    /// bytes, else a new one.
    fn id_of(
        &mut self,
        models: &[(super::ModelKey, Option<AgentModel>)],
        index: usize,
        k: usize,
    ) -> Option<u32> {
        let bytes = models.get(index)?.1.as_ref()?.animation_bytes(k)?;
        let print = fingerprint(bytes);
        let same = |&&(_, m, kk): &&(u32, usize, usize)| {
            models
                .get(m)
                .and_then(|(_, model)| model.as_ref())
                .and_then(|model| model.animation_bytes(kk))
                .is_some_and(|other| other == bytes)
        };
        if let Some(&(id, ..)) = self
            .prints
            .get(&print)
            .and_then(|seen| seen.iter().find(same))
        {
            return Some(id);
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        self.prints.entry(print).or_default().push((id, index, k));
        Some(id)
    }
}

/// One shard of [`FrameSamples`]: the samples by `(id, tick)`.
type Shard = Mutex<HashMap<(u32, i32), Arc<[LocalSample]>>>;

/// One frame's shared samples (see the module docs).
#[derive(Debug)]
pub struct FrameSamples {
    ids: Vec<Option<Vec<Option<u32>>>>,
    shards: [Shard; SHARDS],
}

impl FrameSamples {
    /// [`AgentModel::placed_pose`] from the shared samples, when it would
    /// pose one clip (no cross-fade) on a source with an id; `None` sends
    /// the caller to its own evaluation.
    pub(super) fn placed_pose(
        &self,
        model: &AgentModel,
        model_index: usize,
        animator: &AgentAnimator,
        placement: &Placement,
    ) -> Option<Pose> {
        if animator.tick().is_some() && animator.blend().is_some() {
            return None;
        }
        let k = model.resolved_animation(animator.sequence())?;
        let id = self
            .ids
            .get(model_index)?
            .as_ref()?
            .get(k)
            .copied()
            .flatten()?;
        let skeleton = model.animation_skeleton(k)?;
        let tick = animator.tick().unwrap_or(i32::MIN);
        let shard = self.shards.get(shard_of(id, tick))?;
        let found = shard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(id, tick))
            .cloned();
        let samples = if let Some(samples) = found {
            samples
        } else {
            // Evaluated outside the lock; a race evaluates twice, alike.
            let samples: Arc<[LocalSample]> = skeleton
                .transforms()
                .iter()
                .map(|t| LocalSample::at_tick(t, tick))
                .collect();
            shard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((id, tick), Arc::clone(&samples));
            samples
        };
        Pose::from_samples_viewed(&skeleton, &samples, placement.root(), None).ok()
    }
}

fn shard_of(id: u32, tick: i32) -> usize {
    let mixed = id.wrapping_mul(0x9e37_79b9) ^ tick.cast_unsigned();
    usize::try_from(mixed).unwrap_or(0) % SHARDS
}

fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}
