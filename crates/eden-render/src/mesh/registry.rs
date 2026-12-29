//! The device's mesh pipelines: built once per key, shared by every pass.
//!
//! Before this module every
//! [`MeshPass`](super::MeshPass) held its own shader modules, layout and
//! pipeline map, so the pregame backdrop, the doll and each of fourteen card
//! targets compiled the same pipelines again (measured 18–61 ms apiece),
//! and every pipeline was built lazily **inside record**: the 447–683 ms entry
//! frame was 16 of them.
//!
//! Here, per device:
//! - one [`MeshProgram`] (modules + layout) per [`Program`], built on first use;
//! - one pipeline per (program, [`PipelineKey`], render-pass class), where a
//!   class is a set of **compatible** render passes in vulkano's own sense
//!   (`RenderPass::is_compatible_with`, which is also what it checks when a
//!   pipeline is bound), so a card target and the window share nothing but a
//!   key and never a wrong pipeline;
//! - counters by [`BuildSite`]: a build during record is the stall this module
//!   exists to remove, so [`PipelineStats::in_record`] is what a frame report
//!   and a test watch.
//!
//! **Two threads asking for one key build it once**: the second waits on the
//! first (a pre-warm thread and a loader meet here).
//!
//! **Across processes**: the vendored vulkano sorts the vertex attributes,
//! so the same key is the same create-info in every run and the
//! `VkPipelineCache` file (`crate::pipeline_cache`) serves it. Within one
//! process, sharing the built object is what makes the second ask free.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vulkano::device::Device;
use vulkano::pipeline::{GraphicsPipeline, PipelineLayout};
use vulkano::render_pass::Subpass;
use vulkano::shader::EntryPoint;

use super::{PipelineKey, build_pipeline};
use crate::error::RenderError;
use crate::shadow::surface::Surfaces;

/// Which pair of mesh shaders a pipeline runs (the classic
/// `mesh.vert` / `mesh.frag` programs are gone; every one is on
/// the bindless layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Program {
    /// `mesh_bindless.vert` / `.frag`: `mesh::bindless`.
    Bindless,
    /// `mesh_bindless.vert` / `.frag` under `GAME_OIT`: the OIT pass's draws
    /// (`crate::oit`).
    BindlessOit,
    /// `mesh_bindless.frag` with `GAME_SURFACE` set (a
    /// specialization constant).
    BindlessSurface(Surfaces),
    /// Blended props get wet
    /// too: [`Program::BindlessOit`] with `GAME_SURFACE` set, so a blended
    /// draw's pair half takes the weather and the light of fires as its
    /// solid half does.
    BindlessOitSurface(Surfaces),
    /// `mesh_bindless.frag` under `GAME_GLOW`: a draw in Day and Night's glow
    /// that leaves its depth for the light it gives (`crate::glow`).
    BindlessGlow,
    /// [`Program::BindlessGlow`] with `GAME_SURFACE` set.
    BindlessGlowSurface(Surfaces),
}

impl Program {
    /// The program's byte in a key log (2 was the retired OIT front layer's; it
    /// stands for the glow's, which no log holds).
    pub(crate) const fn log_byte(self) -> u8 {
        match self {
            Self::Bindless => 0,
            Self::BindlessOit => 1,
            Self::BindlessSurface(Surfaces::Weather) => 3,
            Self::BindlessOitSurface(Surfaces::Weather) => 4,
            Self::BindlessSurface(Surfaces::Lights) => 5,
            Self::BindlessOitSurface(Surfaces::Lights) => 6,
            Self::BindlessSurface(Surfaces::Both) => 7,
            Self::BindlessOitSurface(Surfaces::Both) => 8,
            Self::BindlessGlow | Self::BindlessGlowSurface(_) => 2,
        }
    }

    /// [`Self::log_byte`]'s inverse.
    pub(crate) const fn from_log_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Bindless,
            1 => Self::BindlessOit,
            3 => Self::BindlessSurface(Surfaces::Weather),
            4 => Self::BindlessOitSurface(Surfaces::Weather),
            5 => Self::BindlessSurface(Surfaces::Lights),
            6 => Self::BindlessOitSurface(Surfaces::Lights),
            7 => Self::BindlessSurface(Surfaces::Both),
            8 => Self::BindlessOitSurface(Surfaces::Both),
            _ => return None,
        })
    }

    /// Whether this program draws in the OIT pair pass (`crate::oit`).
    pub(crate) const fn is_oit(self) -> bool {
        matches!(self, Self::BindlessOit | Self::BindlessOitSurface(_))
    }

    /// This program's twin with `surfaces`. The pair programs and the glow's
    /// have one too.
    pub(crate) const fn with(self, surfaces: Surfaces) -> Self {
        match self {
            Self::BindlessOit | Self::BindlessOitSurface(_) => Self::BindlessOitSurface(surfaces),
            Self::BindlessGlow | Self::BindlessGlowSurface(_) => {
                Self::BindlessGlowSurface(surfaces)
            }
            Self::Bindless | Self::BindlessSurface(_) => Self::BindlessSurface(surfaces),
        }
    }

    /// What this program does to a surface; `None` for the plain ones.
    const fn surfaces(self) -> Option<Surfaces> {
        match self {
            Self::Bindless | Self::BindlessOit | Self::BindlessGlow => None,
            Self::BindlessSurface(surfaces)
            | Self::BindlessOitSurface(surfaces)
            | Self::BindlessGlowSurface(surfaces) => Some(surfaces),
        }
    }

    /// This program's OIT twin (the plain pair program for a surface twin).
    #[allow(
        clippy::unused_self,
        reason = "one OIT program for every twin; callers keep the twin shape"
    )]
    pub(crate) const fn oit(self) -> Self {
        Self::BindlessOit
    }
}

/// `mesh_bindless.frag` built with `GAME_OIT` (the `build-shaders` example's `VARIANTS`).
const BINDLESS_OIT_FRAG: &[u8] = include_bytes!("../../shaders/mesh_bindless_oit.frag.spv");

/// `mesh_bindless.frag` built with `GAME_GLOW`.
const BINDLESS_GLOW_FRAG: &[u8] = include_bytes!("../../shaders/mesh_bindless_glow.frag.spv");

/// `fragment` with `GAME_SURFACE` set to `surfaces`.
fn surface_stage(fragment: &EntryPoint, surfaces: Surfaces) -> Result<EntryPoint, RenderError> {
    let mut info = fragment.module().specialization_info().clone();
    info.insert(
        crate::shadow::surface::SURFACE_CONSTANT_ID,
        vulkano::shader::SpecializationConstant::I32(surfaces.constant()),
    );
    let module = fragment
        .module()
        .base_module()
        .specialize(info)
        .map_err(|error| RenderError::Vulkan {
            context: "specialise a mesh fragment stage for its surfaces",
            source: error.to_string().into(),
        })?;
    module
        .entry_point(fragment.info().name.as_str())
        .ok_or(RenderError::Vulkan {
            context: "specialise a mesh fragment stage for its surfaces",
            source: "the specialised module lost its entry point".into(),
        })
}

/// A program's shader stages and the layout every one of its pipelines uses.
#[derive(Debug)]
pub(crate) struct MeshProgram {
    pub(crate) vertex: EntryPoint,
    pub(crate) fragment: EntryPoint,
    pub(crate) layout: Arc<PipelineLayout>,
}

/// Why a pipeline was built, for [`PipelineStats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildSite {
    /// While content loads ([`Scene::prepare_pipelines`](crate::Scene::prepare_pipelines)):
    /// off the frame, or at worst on a frame that was already a load.
    Load,
    /// Inside a record: the stall. Should read zero once loaders prepare.
    Record,
    /// On a worker a record started for a key nobody prepared
    /// ([`MeshPipelines::ready_or_build`]): the draw waits, the frame does not.
    Background,
}

/// What the device's pipeline builds have cost so far. Device-wide, and
/// monotonic: a frame report takes the difference between two reads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PipelineStats {
    /// Pipelines built while content loaded.
    pub at_load: u64,
    /// Pipelines built inside a record, mesh and shadow caster alike.
    pub in_record: u64,
    /// Asks answered by a pipeline already built (or being built) for the
    /// same key and a compatible pass.
    pub reused: u64,
    /// Wall time spent building, all sites, milliseconds.
    pub build_ms: f64,
    /// Asks from a record that waited for another thread's build of the same
    /// key: a stall [`PipelineStats::in_record`] does not count (they end as
    /// `reused`). Should read zero once loaders prepare.
    pub record_waits: u64,
    /// Wall time those waits took, milliseconds.
    pub record_wait_ms: f64,
    /// Pipelines a record asked for unprepared and a worker built while the
    /// draw waited (no compile inside a frame).
    pub in_background: u64,
    /// The pass whose pipeline was the latest built inside a record
    /// (`""`: none yet): what a frame report names as the stall's owner.
    pub last_in_record: &'static str,
}

/// One key's pipeline, or the marker that a thread is building it.
#[derive(Debug)]
enum Slot {
    Building,
    Ready(Arc<GraphicsPipeline>),
}

/// One pipeline: its program, its key and the class of its subpass.
pub(crate) type SlotKey = (Program, PipelineKey, usize);

/// One thread's claim to build a slot it marked [`Slot::Building`].
///
/// **Dropped unfulfilled — by an `Err` or by a panic unwinding through the
/// build — it removes the slot and wakes every waiter**, who then build it
/// themselves. Without this, a panicking build left the slot `Building`
/// forever and every later ask, a frame's record included, waited on the
/// condvar with no end.
struct Claim<'a> {
    owner: &'a MeshPipelines,
    slot: SlotKey,
    fulfilled: bool,
}

impl Claim<'_> {
    /// Publishes the built pipeline and wakes the waiters.
    fn fulfil(mut self, pipeline: Arc<GraphicsPipeline>) {
        lock(&self.owner.slots).insert(self.slot, Slot::Ready(pipeline));
        self.owner.fulfilled.fetch_add(1, Ordering::Release);
        self.fulfilled = true;
        self.owner.built.notify_all();
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.fulfilled {
            lock(&self.owner.slots).remove(&self.slot);
            self.owner.built.notify_all();
        }
    }
}

/// The device's mesh programs and pipelines. Held by
/// [`RenderDevice`](crate::RenderDevice) behind an `Arc`, so every clone of
/// the device shares one.
#[derive(Debug)]
pub(crate) struct MeshPipelines {
    device: Arc<Device>,
    programs: Mutex<HashMap<Program, Arc<MeshProgram>>>,
    /// One representative subpass per compatibility class; a class id is an
    /// index here and is never reused.
    classes: Mutex<Vec<Subpass>>,
    slots: Mutex<HashMap<SlotKey, Slot>>,
    built: Condvar,
    /// The builds that have succeeded ([`MeshPipelines::ended`]).
    fulfilled: AtomicU64,
    at_load: AtomicU64,
    in_record: AtomicU64,
    reused: AtomicU64,
    build_micros: AtomicU64,
    record_waits: AtomicU64,
    record_wait_micros: AtomicU64,
    in_background: AtomicU64,
    /// [`PipelineStats::last_in_record`].
    last_in_record: Mutex<&'static str>,
    /// Every record on this device builds a miss on a worker, whatever its
    /// pass was told ([`MeshPipelines::set_records_off_thread`]).
    records_off_thread: std::sync::atomic::AtomicBool,
    /// Slots a worker was started for ([`MeshPipelines::ready_or_build`]),
    /// so a record asking again does not start another.
    started: Mutex<std::collections::HashSet<SlotKey>>,
    /// Slots whose background build failed or panicked: never started again.
    failed: Mutex<std::collections::HashSet<SlotKey>>,
    /// Test only: background build workers started.
    #[cfg(test)]
    workers: AtomicU64,
    /// Test only: the next build panics, to prove the claim's cleanup.
    #[cfg(test)]
    panic_next_build: std::sync::atomic::AtomicBool,
    /// Test only: how many times an ask has started waiting on the condvar.
    #[cfg(test)]
    waiting: AtomicU64,
}

/// A build thread's stack: `compose.rs`' deep stack, for its reason
/// (vulkano's SPIR-V validation overflows a small one unoptimized).
pub(crate) const BUILD_STACK: usize = 32 * 1024 * 1024;

/// A background build's place in its cache's `started` set. However the
/// build ends, even by a panic, the key leaves `started` when the mark drops;
/// unless [`BuildMark::done`] was called it first joins `failed`, whose keys
/// are never started again (a build that fails once fails every frame).
pub(crate) struct BuildMark<'a, K: Clone + Eq + std::hash::Hash> {
    key: K,
    started: &'a Mutex<std::collections::HashSet<K>>,
    failed: &'a Mutex<std::collections::HashSet<K>>,
    done: bool,
}

impl<'a, K: Clone + Eq + std::hash::Hash> BuildMark<'a, K> {
    /// The mark of `key`, already in `started`.
    pub(crate) fn new(
        key: K,
        started: &'a Mutex<std::collections::HashSet<K>>,
        failed: &'a Mutex<std::collections::HashSet<K>>,
    ) -> Self {
        Self {
            key,
            started,
            failed,
            done: false,
        }
    }

    /// The build succeeded.
    pub(crate) fn done(mut self) {
        self.done = true;
    }
}

impl<K: Clone + Eq + std::hash::Hash> Drop for BuildMark<'_, K> {
    fn drop(&mut self) {
        // Failed before it leaves `started`, so no ask sees it in neither.
        if !self.done {
            lock(self.failed).insert(self.key.clone());
        }
        lock(self.started).remove(&self.key);
    }
}

/// Runs `build` on every item, on up to one thread per core: a pipeline
/// build costs the driver 40-300 ms, and a map's 30-80 distinct keys one
/// after another were seconds of its load. Every item is tried.
///
/// # Errors
///
/// The first failed item's, or a thread that would not start.
pub(crate) fn build_side_by_side<T: Sync>(
    items: &[T],
    build: impl Fn(&T) -> Result<(), RenderError> + Sync,
) -> Result<(), RenderError> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(items.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || -> Result<(), RenderError> {
        let mut first = Ok(());
        while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
            first = first.and(build(item));
        }
        first
    };
    std::thread::scope(|scope| {
        let workers = (0..threads)
            .map(|_| {
                std::thread::Builder::new()
                    .stack_size(BUILD_STACK)
                    .spawn_scoped(scope, work)
            })
            .collect::<Vec<_>>();
        // Every worker is joined, the first failure kept.
        let mut first = Ok(());
        for worker in workers {
            let done = worker
                .map_err(|error| RenderError::Vulkan {
                    context: "start a pipeline build thread",
                    source: error.into(),
                })
                .and_then(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                });
            first = first.and(done);
        }
        first
    })
}

/// Asks for `items`, each by `ask`, which says whether a worker still builds
/// it: with a load side by side, all built on return ([`build_side_by_side`]),
/// else one after another. Returns whether any is still being built.
///
/// # Errors
///
/// As `ask`.
pub(crate) fn ask_all<T: Sync>(
    items: &[T],
    site: BuildSite,
    ask: impl Fn(&T) -> Result<bool, RenderError> + Sync,
) -> Result<bool, RenderError> {
    if site == BuildSite::Load {
        return build_side_by_side(items, |item| ask(item).map(drop)).map(|()| false);
    }
    items
        .iter()
        .try_fold(false, |waits, item| Ok(ask(item)? || waits))
}

/// Locks `mutex`, taking the data back from a poisoned lock: every value
/// behind these locks is a cache that stays consistent across a panic (an
/// entry is either whole or absent).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl MeshPipelines {
    pub(crate) fn new(device: Arc<Device>) -> Self {
        Self {
            device,
            programs: Mutex::new(HashMap::new()),
            classes: Mutex::new(Vec::new()),
            slots: Mutex::new(HashMap::new()),
            built: Condvar::new(),
            fulfilled: AtomicU64::new(0),
            at_load: AtomicU64::new(0),
            in_record: AtomicU64::new(0),
            reused: AtomicU64::new(0),
            build_micros: AtomicU64::new(0),
            record_waits: AtomicU64::new(0),
            record_wait_micros: AtomicU64::new(0),
            in_background: AtomicU64::new(0),
            last_in_record: Mutex::new(""),
            records_off_thread: std::sync::atomic::AtomicBool::new(false),
            started: Mutex::new(std::collections::HashSet::new()),
            failed: Mutex::new(std::collections::HashSet::new()),
            #[cfg(test)]
            workers: AtomicU64::new(0),
            #[cfg(test)]
            panic_next_build: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            waiting: AtomicU64::new(0),
        }
    }

    /// `program`'s stages and layout, built the first time anything asks.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a shader module or layout failure.
    pub(super) fn program(&self, program: Program) -> Result<Arc<MeshProgram>, RenderError> {
        let mut programs = lock(&self.programs);
        if let Some(held) = programs.get(&program) {
            return Ok(Arc::clone(held));
        }
        let built = Arc::new(match program {
            Program::Bindless => super::bindless::bindless_program(&self.device)?,
            // The plain program's stages and layout, its
            // fragment stage specialised (`surface.glsl`'s `GAME_SURFACE`); the
            // pair programs the plain program's layout itself, so its sets
            // bind unchanged.
            Program::BindlessSurface(_)
            | Program::BindlessOit
            | Program::BindlessOitSurface(_)
            | Program::BindlessGlow
            | Program::BindlessGlowSurface(_) => {
                let held = if let Some(held) = programs.get(&Program::Bindless) {
                    Arc::clone(held)
                } else {
                    let held = Arc::new(super::bindless::bindless_program(&self.device)?);
                    programs.insert(Program::Bindless, Arc::clone(&held));
                    held
                };
                let own = match program {
                    Program::BindlessOit | Program::BindlessOitSurface(_) => {
                        Some(("mesh_bindless_oit.frag", BINDLESS_OIT_FRAG))
                    }
                    Program::BindlessGlow | Program::BindlessGlowSurface(_) => {
                        Some(("mesh_bindless_glow.frag", BINDLESS_GLOW_FRAG))
                    }
                    Program::Bindless | Program::BindlessSurface(_) => None,
                };
                let fragment = match own {
                    Some((name, spirv)) => crate::shaders::entry_point(&self.device, name, spirv)?,
                    None => held.fragment.clone(),
                };
                let fragment = match program.surfaces() {
                    Some(surfaces) => surface_stage(&fragment, surfaces)?,
                    None => fragment,
                };
                MeshProgram {
                    vertex: held.vertex.clone(),
                    fragment,
                    layout: Arc::clone(&held.layout),
                }
            }
        });
        programs.insert(program, Arc::clone(&built));
        Ok(built)
    }

    /// The compatibility class of `subpass`: the first registered subpass
    /// with the same index in a render pass vulkano calls compatible.
    pub(crate) fn class_of(&self, subpass: &Subpass) -> usize {
        let mut classes = lock(&self.classes);
        let found = classes.iter().position(|held| {
            held.index() == subpass.index()
                && held.render_pass().is_compatible_with(subpass.render_pass())
        });
        found.unwrap_or_else(|| {
            classes.push(subpass.clone());
            classes.len().saturating_sub(1)
        })
    }

    /// The pipeline for `key` under `program` in `class` (from
    /// [`Self::class_of`] on `subpass`), built here if nobody has, or waited
    /// for if another thread is building it.
    ///
    /// # Errors
    ///
    /// As `build_pipeline`. A failed build leaves no entry, so the next ask
    /// tries again rather than inheriting the failure.
    pub(super) fn pipeline(
        &self,
        program: Program,
        key: PipelineKey,
        class: usize,
        subpass: &Subpass,
        site: BuildSite,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        let slot = (program, key, class);
        let claim = {
            let mut slots = lock(&self.slots);
            let mut waited: Option<Instant> = None;
            let claim = loop {
                match slots.get(&slot) {
                    Some(Slot::Ready(pipeline)) => {
                        self.reused.fetch_add(1, Ordering::Relaxed);
                        let pipeline = Arc::clone(pipeline);
                        drop(slots);
                        self.note_wait(site, waited);
                        return Ok(pipeline);
                    }
                    Some(Slot::Building) => {
                        waited.get_or_insert_with(Instant::now);
                        #[cfg(test)]
                        self.waiting.fetch_add(1, Ordering::Relaxed);
                        slots = self
                            .built
                            .wait(slots)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                    }
                    None => {
                        slots.insert(slot, Slot::Building);
                        break Claim {
                            owner: self,
                            slot,
                            fulfilled: false,
                        };
                    }
                }
            };
            drop(slots);
            self.note_wait(site, waited);
            claim
        };

        let started = Instant::now();
        #[cfg(test)]
        assert!(
            !self.panic_next_build.swap(false, Ordering::Relaxed),
            "a test asked this build to panic"
        );
        let built = self.program(program).and_then(|shaders| {
            let build = if program.is_oit() {
                super::pipeline::build_oit_pipeline
            } else {
                build_pipeline
            };
            build(
                &self.device,
                subpass,
                key,
                [&shaders.vertex, &shaders.fragment],
                &shaders.layout,
            )
        });
        self.note_build_by(site, started.elapsed(), "mesh");
        // An `Err` drops the claim unfulfilled, as a panic above does: the slot
        // is removed and every waiter woken to build it itself.
        let pipeline = built?;
        claim.fulfil(Arc::clone(&pipeline));
        Ok(pipeline)
    }

    /// Counts one ask that waited for another thread's build: in a record
    /// that is a stall `in_record` does not see, so it is counted apart.
    pub(crate) fn note_wait(&self, site: BuildSite, since: Option<Instant>) {
        let (Some(since), BuildSite::Record) = (since, site) else {
            return;
        };
        self.record_waits.fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.record_wait_micros.fetch_add(micros, Ordering::Relaxed);
    }

    /// Counts one build that happened outside [`Self::pipeline`] (the shadow
    /// casters' own cache) against `site`; `pass` names it when it was inside
    /// a record ([`PipelineStats::last_in_record`]).
    pub(crate) fn note_build_by(&self, site: BuildSite, took: Duration, pass: &'static str) {
        let counter = match site {
            BuildSite::Load => &self.at_load,
            BuildSite::Record => {
                *lock(&self.last_in_record) = pass;
                &self.in_record
            }
            BuildSite::Background => &self.in_background,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        self.build_micros.fetch_add(micros, Ordering::Relaxed);
    }

    /// The counters so far.
    pub(crate) fn stats(&self) -> PipelineStats {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a diagnostic sum, exact below 2^53 microseconds"
        )]
        let ms = |micros: &AtomicU64| micros.load(Ordering::Relaxed) as f64 / 1000.0;
        PipelineStats {
            at_load: self.at_load.load(Ordering::Relaxed),
            in_record: self.in_record.load(Ordering::Relaxed),
            reused: self.reused.load(Ordering::Relaxed),
            build_ms: ms(&self.build_micros),
            record_waits: self.record_waits.load(Ordering::Relaxed),
            record_wait_ms: ms(&self.record_wait_micros),
            in_background: self.in_background.load(Ordering::Relaxed),
            last_in_record: *lock(&self.last_in_record),
        }
    }

    /// Makes every record on this device build a missing pipeline on a
    /// worker, the draw waiting, whatever its pass was told (the window's
    /// device: 30-39 were still built
    /// inside records by passes nobody switched). A pass
    /// told explicitly keeps its own rule (a one-shot card renders once and
    /// must draw everything).
    pub(crate) fn set_records_off_thread(&self, on: bool) {
        self.records_off_thread.store(on, Ordering::Relaxed);
    }

    /// [`Self::set_records_off_thread`].
    pub(crate) fn records_off_thread(&self) -> bool {
        self.records_off_thread.load(Ordering::Relaxed)
    }

    /// The pipeline for `key` under `program` in `class` when it is built;
    /// otherwise queues its build ([`crate::build_queue`], once per slot,
    /// ahead of the speculative builds) and returns `None`, and the record
    /// skips the draw until it is ready (65 pipelines were once built inside
    /// records).
    ///
    /// # Errors
    ///
    /// None since the builds are queued; the record's caller keeps its error
    /// path.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the record's error path; a queued build cannot fail to start"
    )]
    pub(crate) fn ready_or_build(
        pipelines: &Arc<Self>,
        program: Program,
        key: PipelineKey,
        subpass: &Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        let class = pipelines.class_of(subpass);
        let slot = (program, key, class);
        if let Some(Slot::Ready(pipeline)) = lock(&pipelines.slots).get(&slot) {
            pipelines.reused.fetch_add(1, Ordering::Relaxed);
            return Ok(Some(Arc::clone(pipeline)));
        }
        if lock(&pipelines.failed).contains(&slot) || !lock(&pipelines.started).insert(slot) {
            return Ok(None);
        }
        let (worker, subpass) = (Arc::clone(pipelines), subpass.clone());
        #[cfg(test)]
        pipelines.workers.fetch_add(1, Ordering::Relaxed);
        let job = move || {
            // A failed or panicking build marks the slot failed: its
            // draws stay skipped and no worker is started for it again.
            let mark = BuildMark::new(slot, &worker.started, &worker.failed);
            match worker.pipeline(program, key, class, &subpass, BuildSite::Background) {
                Ok(_) => mark.done(),
                Err(error) => tracing::warn!(
                    %error,
                    "a background mesh pipeline build failed; it is not retried"
                ),
            }
        };
        crate::build_queue::global().push(
            crate::build_queue::tag("mesh", &slot),
            crate::build_queue::Level::Waited,
            "mesh",
            Box::new(job),
        );
        Ok(None)
    }

    /// A count that moves with every build that ends, a worker's failed ones
    /// too: while it stands still, no draw that waits can go on.
    pub(crate) fn ended(&self) -> u64 {
        let failed = u64::try_from(lock(&self.failed).len()).unwrap_or(u64::MAX);
        self.fulfilled
            .load(Ordering::Acquire)
            .saturating_add(failed)
    }

    /// Drops the built ones from `slots`; returns whether a worker failed to
    /// build one that is left.
    pub(crate) fn retain_missing(&self, slots: &mut Vec<SlotKey>) -> bool {
        {
            let held = lock(&self.slots);
            slots.retain(|slot| !matches!(held.get(slot), Some(Slot::Ready(_))));
        }
        let failed = lock(&self.failed);
        slots.iter().any(|slot| failed.contains(slot))
    }

    /// Whether a worker still builds the pipeline that
    /// [`Self::ready_or_build`] was asked for; not one whose build failed.
    pub(super) fn builds(&self, slot: &(Program, PipelineKey, usize)) -> bool {
        lock(&self.started).contains(slot)
    }

    /// Test only: `slots` count as failed, and as not built.
    #[cfg(test)]
    pub(crate) fn fail(&self, slots: &[SlotKey]) {
        // A build that still runs would set its slot again.
        while slots.iter().any(|slot| self.builds(slot)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        lock(&self.slots).retain(|slot, _| !slots.contains(slot));
        lock(&self.failed).extend(slots.iter().copied());
    }

    /// Test only: makes the next build on this device panic.
    #[cfg(test)]
    pub(crate) fn panic_next_build(&self) {
        self.panic_next_build.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests;
