//! How far a map load has got: written by the thread doing the load, read by
//! the window drawing the progress bar.
//!
//! # One word, so a reader never sees half an update
//!
//! Stage, items done and items total are packed into a single `AtomicU64`
//! ([`LoadProgress::snapshot`] reads all three at once). Three separate atomics
//! would let the window read a new stage beside the previous stage's `done`,
//! and the bar would jump backwards for a frame.
//!
//! # Monotonic by construction
//!
//! [`LoadProgress::begin`] ignores a stage that is not later than the current
//! one, and [`LoadProgress::advance_to`] never lowers `done`. So
//! [`Snapshot::fraction`] only ever grows while one load runs, whatever order
//! the loaders report in. A load that skips a stage (an interior has no
//! foliage) simply jumps over it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use eden_store::AssetSource;

use crate::scene::geometry::SceneTexture;

/// The stages of one map load, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum LoadStage {
    /// The map container and its heightfield.
    Terrain = 0,
    /// The ground's tile textures and mesh bake.
    Ground = 1,
    /// Prop instances: model decodes and the bake.
    Props = 2,
    /// The props' base textures.
    PropTextures = 3,
    /// Foliage placements: model decodes and the bake.
    Foliage = 4,
    /// The foliage's textures.
    FoliageTextures = 5,
    /// Light, sky and water.
    Environment = 6,
    /// Handing everything to the GPU, on the render thread.
    Upload = 7,
}

impl LoadStage {
    /// Every stage, in order.
    pub const ALL: [Self; 8] = [
        Self::Terrain,
        Self::Ground,
        Self::Props,
        Self::PropTextures,
        Self::Foliage,
        Self::FoliageTextures,
        Self::Environment,
        Self::Upload,
    ];

    /// What the progress bar says for this stage.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Terrain => "terrain",
            Self::Ground => "ground textures",
            Self::Props => "props",
            Self::PropTextures => "prop textures",
            Self::Foliage => "foliage",
            Self::FoliageTextures => "foliage textures",
            Self::Environment => "sky and water",
            Self::Upload => "GPU upload",
        }
    }

    fn from_index(index: u8) -> Self {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .unwrap_or(Self::Upload)
    }
}

/// Bits per count in the packed word; counts saturate here.
const COUNT_BITS: u32 = 28;
const COUNT_MAX: u64 = (1 << COUNT_BITS) - 1;

fn pack(stage: LoadStage, done: u64, total: u64) -> u64 {
    (u64::from(stage as u8) << (2 * COUNT_BITS))
        | (done.min(COUNT_MAX) << COUNT_BITS)
        | total.min(COUNT_MAX)
}

fn unpack(word: u64) -> Snapshot {
    let stage = u8::try_from(word >> (2 * COUNT_BITS)).unwrap_or(u8::MAX);
    Snapshot {
        stage: LoadStage::from_index(stage),
        done: (word >> COUNT_BITS) & COUNT_MAX,
        total: word & COUNT_MAX,
    }
}

/// The shared progress of one load, and its cancellation flag.
#[derive(Debug)]
pub struct LoadProgress {
    word: AtomicU64,
    cancelled: AtomicBool,
}

impl Default for LoadProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadProgress {
    /// A load at the start of [`LoadStage::Terrain`], nothing done.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            word: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
        }
    }

    /// Enters `stage` with `total` items. Ignored unless `stage` is later than
    /// the current one, which is what keeps the bar monotonic.
    pub fn begin(&self, stage: LoadStage, total: usize) {
        let total = u64::try_from(total).unwrap_or(COUNT_MAX);
        let _ = self
            .word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                (stage > unpack(word).stage).then(|| pack(stage, 0, total))
            });
    }

    /// Records `done` items finished in `stage`. Ignored if the load has moved
    /// past `stage`, and never lowers the count.
    pub fn advance_to(&self, stage: LoadStage, done: usize) {
        let done = u64::try_from(done).unwrap_or(COUNT_MAX);
        let _ = self
            .word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |word| {
                let now = unpack(word);
                (now.stage == stage && done > now.done).then(|| pack(stage, done, now.total))
            });
    }

    /// The stage, done and total, read together.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        unpack(self.word.load(Ordering::Acquire))
    }

    /// Asks the loading thread to stop at its next check.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Whether [`LoadProgress::cancel`] has been called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// One consistent reading of a [`LoadProgress`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The stage running.
    pub stage: LoadStage,
    /// Items finished in it.
    pub done: u64,
    /// Items it has; `0` when the stage has no countable parts.
    pub total: u64,
}

impl Snapshot {
    /// The whole load's progress, `0..=1`: finished stages plus the running
    /// stage's share, each stage an equal slice.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "a progress bar needs no more than f32's 24 bits"
    )]
    pub fn fraction(self) -> f32 {
        let within = if self.total == 0 {
            0.0
        } else {
            (self.done.min(self.total) as f32) / (self.total as f32)
        };
        let stages = LoadStage::ALL.len() as f32;
        ((f32::from(self.stage as u8) + within) / stages).clamp(0.0, 1.0)
    }

    /// `"props 120/2398"`, or just the stage label when it has no count.
    #[must_use]
    pub fn label(self) -> String {
        if self.total == 0 {
            self.stage.label().to_owned()
        } else {
            format!("{} {}/{}", self.stage.label(), self.done, self.total)
        }
    }
}

/// Textures decoded in small batches, so a long texture stage moves the bar.
///
/// The same decoder, the same order and the same result as one
/// `decode_base_textures` call over the whole list; only the prefetch is split.
pub(crate) fn decode_textures_reporting(
    source: &dyn AssetSource,
    wanted: &[u32],
    stage: LoadStage,
    progress: &LoadProgress,
) -> (Vec<SceneTexture>, usize) {
    // Wide enough that `decode_base_textures` keeps every core busy.
    const BATCH: usize = 64;
    progress.begin(stage, wanted.len());
    let mut textures = Vec::with_capacity(wanted.len());
    let mut refused = 0_usize;
    let mut done = 0_usize;
    for batch in wanted.chunks(BATCH) {
        // A superseded load decodes no more.
        if progress.is_cancelled() {
            break;
        }
        let (decoded, batch_refused) =
            crate::scene::geometry::decode_base_textures(source, batch.to_vec());
        textures.extend(decoded);
        refused = refused.saturating_add(batch_refused);
        done = done.saturating_add(batch.len());
        progress.advance_to(stage, done);
    }
    (textures, refused)
}

#[cfg(test)]
mod tests {
    use super::{LoadProgress, LoadStage};

    #[test]
    fn the_fraction_only_grows_and_a_stage_cannot_go_back() {
        let progress = LoadProgress::new();
        let mut last = progress.snapshot().fraction();
        let mut step = |f: &dyn Fn(&LoadProgress)| {
            f(&progress);
            let now = progress.snapshot().fraction();
            assert!(now >= last, "{now} < {last}");
            last = now;
        };
        step(&|p| p.begin(LoadStage::Props, 10));
        step(&|p| p.advance_to(LoadStage::Props, 4));
        step(&|p| p.advance_to(LoadStage::Props, 2)); // lower: ignored
        step(&|p| p.begin(LoadStage::Ground, 5)); // earlier stage: ignored
        step(&|p| p.advance_to(LoadStage::Ground, 5)); // not the running stage
        step(&|p| p.begin(LoadStage::Foliage, 0)); // skips PropTextures
        step(&|p| p.begin(LoadStage::Upload, 0));
        let snap = progress.snapshot();
        assert_eq!(snap.stage, LoadStage::Upload);
        assert!((snap.fraction() - 7.0 / 8.0).abs() < 1e-6);
    }

    #[test]
    fn a_snapshot_reads_stage_done_and_total_together() {
        let progress = LoadProgress::new();
        progress.begin(LoadStage::Props, 2398);
        progress.advance_to(LoadStage::Props, 120);
        let snap = progress.snapshot();
        assert_eq!(
            (snap.stage, snap.done, snap.total),
            (LoadStage::Props, 120, 2398)
        );
        assert_eq!(snap.label(), "props 120/2398");
        // Halfway through stage 2 of 8.
        progress.advance_to(LoadStage::Props, 1199);
        let half = progress.snapshot().fraction();
        assert!((half - 2.5 / 8.0).abs() < 1e-3, "{half}");
        // A count past the packed width saturates instead of spilling into the
        // stage bits.
        progress.begin(LoadStage::Foliage, usize::MAX);
        progress.advance_to(LoadStage::Foliage, usize::MAX);
        let snap = progress.snapshot();
        assert_eq!(snap.stage, LoadStage::Foliage);
        assert_eq!(snap.done, snap.total);
    }
}
