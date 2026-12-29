//! What one agent model load cost, phase by phase.
//!
//! Every new player entering view is loaded on the frame thread, as the
//! client loads it, so each phase here is frame
//! time. Filled by `AgentModel::load*` and `AgentLoader::load`; read by
//! `eden-cli`'s `EDEN_FRAME_TIMING` report.

use std::time::{Duration, Instant};

/// Wall time per phase of one model load. A phase a load did not run (an
/// NPC has no atlases) stays zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadPhases {
    /// The composite data file (`COMPOSITE_DATA_FILE_ID`): fetch and parse,
    /// or the session's parsed copy.
    pub composite: Duration,
    /// `resolve_dyed`: appearance and worn pieces to part files.
    pub resolve: Duration,
    /// The skeleton file's `0x0FA1`, `0x0FA6` and `0x0FA8`.
    pub skeleton: Duration,
    /// Every part file's geometry (`load_model_parts_with`).
    pub geometry: Duration,
    /// The parts' base and stage textures (`load_part_textures`).
    pub textures: Duration,
    /// The parts' `DDS ` cube maps.
    pub cubes: Duration,
    /// The composite atlases, whole (`build_atlases_*`), of which the next
    /// five are parts.
    pub atlases: Duration,
    /// Atlas source images: `.dat` fetch.
    pub source_fetch: Duration,
    /// Atlas source images: ATEX parse and level-0 decode.
    pub source_decode: Duration,
    /// Atlas source images: expansion to `R8G8B8A8`.
    pub source_expand: Duration,
    /// The blits (`eden_assets::composite::execute`).
    pub blit: Duration,
    /// Atlas source images asked for (colour and mask).
    pub sources: u32,
    /// Of those, served already decoded.
    pub source_hits: u32,
    /// The cape's emblem atlas.
    pub emblem: Duration,
    /// `AgentModel::assemble`.
    pub assemble: Duration,
    /// The `0x0FA8` additional animation files.
    pub additional: Duration,
    /// `AgentModel::resolve_animations`.
    pub animations: Duration,
    /// The whole load.
    pub total: Duration,
}

impl LoadPhases {
    /// Runs `f`, adding its wall time to `slot`.
    pub(crate) fn time<T>(slot: &mut Duration, f: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let out = f();
        *slot = slot.saturating_add(began.elapsed());
        out
    }

    /// Adds one source image's decode to the `source_*` phases.
    pub(crate) fn add_source(&mut self, split: SourcePhases) {
        self.source_fetch = self.source_fetch.saturating_add(split.fetch);
        self.source_decode = self.source_decode.saturating_add(split.decode);
        self.source_expand = self.source_expand.saturating_add(split.expand);
    }
}

/// An atlas source image's decode, split ([`LoadPhases`]'s `source_*`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SourcePhases {
    pub(crate) fetch: Duration,
    pub(crate) decode: Duration,
    pub(crate) expand: Duration,
}
