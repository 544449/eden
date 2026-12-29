//! Where a [`MeshPass`] gets its pipelines: the device's registry at load
//! ([`MeshPass::prepare_pipelines`]) or, when nobody prepared, inside a record.
//!
//! A pipeline built
//! inside a record is a frame stall, so loaders prepare every key a scene
//! owns, culled or not, and [`PipelineStats::in_record`] shows any the record
//! still had to build.

use std::sync::Arc;

use vulkano::pipeline::GraphicsPipeline;

use super::registry::{BuildSite, MeshPipelines, Program, SlotKey};
use super::{Blend, DepthFunc, DepthRule, GpuMesh, MeshPass, PipelineKey, PipelineStats};
use crate::error::RenderError;
use crate::shadow::surface::Surfaces;

/// What [`MeshPass::prepare_pipelines`] builds one pipeline for: a draw's mesh,
/// blend, depth rule and cull, and its band.
pub(crate) type PartState<'a> = (
    (&'a GpuMesh, Option<Blend>, DepthRule, crate::FaceCull),
    crate::DrawBand,
);

/// A [`PartState`] in the OIT pair pass, which has no bands.
pub(crate) type PairState<'a> = (&'a GpuMesh, Option<Blend>, DepthRule, crate::FaceCull);

impl PipelineKey {
    /// [`Self::for_draw`] from the fields alone, for a caller that holds
    /// a part rather than a draw ([`MeshPass::prepare_pipelines`]). One
    /// function, so a key prepared at load is the key the record asks for.
    pub(super) const fn for_state(
        self,
        blend: Option<Blend>,
        depth: DepthRule,
        cull: crate::FaceCull,
        air: bool,
    ) -> Self {
        Self {
            blend,
            depth,
            cull,
            air,
            ..self
        }
    }

    /// This key on the OIT pass (`crate::oit`): the pair blend replaces the
    /// draw's, and nothing there writes depth (it tests the solid halves').
    pub(super) const fn for_oit(self) -> Self {
        Self {
            blend: None,
            depth: DepthRule {
                test: true,
                write: false,
                func: DepthFunc::LessOrEqual,
            },
            air: true,
            ..self.without_leaf()
        }
    }

    /// This key in the glow, whose stage has no froxel volume to leave out.
    pub(super) const fn for_glow(self) -> Self {
        Self { air: true, ..self }
    }
}

impl MeshPass {
    /// [`MeshPass::pipeline_for`] on the OIT pair pass (`crate::oit`):
    /// `program`'s OIT twin, `key` as [`PipelineKey::for_oit`], built against
    /// `subpass`.
    pub(super) fn oit_pipeline_for(
        &mut self,
        program: Program,
        key: PipelineKey,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        self.pair_pipeline_for((program.oit(), key.for_oit()), subpass)
    }

    /// [`MeshPass::pipeline_for`] for a draw in a glow that lights the world,
    /// whose pass is `subpass`.
    pub(super) fn glow_pipeline_for(
        &mut self,
        key: PipelineKey,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        self.pair_pipeline_for((Program::BindlessGlow, key.for_glow()), subpass)
    }

    /// A pair-pass pipeline: the pass's, or the device's for `subpass`.
    /// While the shadow receiver turns the surfaces on, the
    /// program's surface twin; the plain pipeline while the twin still
    /// builds, as [`MeshPass::pipeline_for`].
    fn pair_pipeline_for(
        &mut self,
        (program, key): (Program, PipelineKey),
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if let Some(surfaces) = self.shadow.surfaces() {
            let twin = self.pair_pipeline_exact((program.with(surfaces), key), subpass)?;
            if let Some(pipeline) = twin.or_else(|| self.held_part(program, surfaces, key)) {
                return Ok(Some(pipeline));
            }
        }
        self.pair_pipeline_exact((program, key), subpass)
    }

    /// While `program`'s twin with `surfaces` builds: a twin with a part of
    /// them that this pass has drawn, so the ground stays wet when the fires
    /// are lit, and lit when the rain starts.
    fn held_part(
        &self,
        program: Program,
        surfaces: Surfaces,
        key: PipelineKey,
    ) -> Option<Arc<GraphicsPipeline>> {
        let held = |&part: &Surfaces| self.pipelines.get(&(program.with(part), key));
        surfaces.parts().iter().find_map(held).map(Arc::clone)
    }

    /// [`MeshPass::pair_pipeline_for`] for exactly `program`.
    fn pair_pipeline_exact(
        &mut self,
        (program, key): (Program, PipelineKey),
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if let Some(pipeline) = self.pipelines.get(&(program, key)) {
            return Ok(Some(Arc::clone(pipeline)));
        }
        let pipeline = self.device_pipeline(program, key, subpass)?;
        if let Some(pipeline) = pipeline.as_ref() {
            self.pipelines.insert((program, key), Arc::clone(pipeline));
        }
        Ok(pipeline)
    }

    /// The device's pipeline for `key` against `subpass`, asked for by a
    /// record: built now (counted as [`PipelineStats::in_record`]), or, with
    /// [`MeshPass::set_async_builds`], started on a worker and `None` until it
    /// is ready, the draw skipped meanwhile.
    fn device_pipeline(
        &self,
        program: Program,
        key: PipelineKey,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if self.builds_off_thread() {
            return super::registry::MeshPipelines::ready_or_build(
                self.device.mesh_pipelines_shared(),
                program,
                key,
                subpass,
            );
        }
        let pipelines = self.device.mesh_pipelines();
        let class = pipelines.class_of(subpass);
        pipelines
            .pipeline(program, key, class, subpass, BuildSite::Record)
            .map(Some)
    }

    /// Whether a record's unprepared pipeline is built on a worker, the draw
    /// skipped until it is ready (the window), rather than built inside the record
    /// (a one-frame shot, which must draw everything it is given).
    pub(crate) const fn set_async_builds(&mut self, on: bool) {
        self.async_builds = Some(on);
    }

    /// Whether a record's miss is built on a worker: as
    /// [`MeshPass::set_async_builds`] said, else as the device says.
    pub(crate) fn builds_off_thread(&self) -> bool {
        self.async_builds
            .unwrap_or_else(|| self.device.mesh_pipelines().records_off_thread())
    }

    /// The pipeline for one key, asked for by a record: the device's, or as
    /// [`MeshPass::device_pipeline`] when no loader prepared it.
    pub(super) fn pipeline_for(
        &mut self,
        program: Program,
        key: PipelineKey,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        // While the shadow receiver turns the surfaces on,
        // the surface twin; the plain pipeline while the twin still builds,
        // so nothing goes missing the moment the weather starts.
        if let Some(surfaces) = self.shadow.surfaces() {
            let twin = self.pipeline_for_exact(program.with(surfaces), key)?;
            if let Some(pipeline) = twin.or_else(|| self.held_part(program, surfaces, key)) {
                return Ok(Some(pipeline));
            }
        }
        self.pipeline_for_exact(program, key)
    }

    /// [`MeshPass::pipeline_for`] for exactly `program`.
    fn pipeline_for_exact(
        &mut self,
        program: Program,
        key: PipelineKey,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if let Some(pipeline) = self.pipelines.get(&(program, key)) {
            return Ok(Some(Arc::clone(pipeline)));
        }
        let pipeline = self.device_pipeline(program, key, &self.subpass.clone())?;
        if let Some(pipeline) = pipeline.as_ref() {
            self.pipelines.insert((program, key), Arc::clone(pipeline));
        }
        Ok(pipeline)
    }

    /// `program`, and the twin of it the shadow receiver asks for, each for
    /// every one of `keys`. The plain one too while there is a twin: the env
    /// probe's faces draw with it, and so does everything from the frame on in
    /// which the light or the weather ends.
    fn surfaced(&self, program: Program, keys: &[PipelineKey]) -> Vec<(Program, PipelineKey)> {
        let twin = self.shadow.surfaces().map(|s| program.with(s));
        std::iter::once(program)
            .chain(twin)
            .flat_map(|program| keys.iter().map(move |&key| (program, key)))
            .collect()
    }

    /// Builds, now, every pipeline `parts` will ask for when recorded, so the
    /// record builds none. Each part is its mesh, the three draw-state fields
    /// [`PipelineKey::for_state`] takes and the band it is drawn in. Returns how many distinct pipelines were
    /// asked for (built here, or already the device's).
    ///
    /// # Errors
    ///
    /// As a pipeline build.
    pub(crate) fn prepare_pipelines<'a>(
        &self,
        parts: impl IntoIterator<Item = PartState<'a>>,
    ) -> Result<usize, RenderError> {
        self.build_for(&self.stage_asks(parts), &self.subpass)
    }

    /// [`MeshPass::prepare_pipelines`] on workers: returns at once.
    ///
    /// # Errors
    ///
    /// As [`MeshPipelines::ready_or_build`].
    pub(crate) fn queue_pipelines<'a>(
        &self,
        parts: impl IntoIterator<Item = PartState<'a>>,
    ) -> Result<usize, RenderError> {
        self.queue_for(&self.stage_asks(parts), &self.subpass)
    }

    /// The pipelines `parts` ask for when recorded, each once; in the key log.
    fn stage_asks<'a>(
        &self,
        parts: impl IntoIterator<Item = PartState<'a>>,
    ) -> Vec<(Program, PipelineKey)> {
        let mut keys: Vec<PipelineKey> = parts
            .into_iter()
            .map(|((mesh, blend, depth, cull), band)| {
                let air = crate::world_order::fogs_itself(band);
                mesh.key.for_state(blend, depth, cull, air)
            })
            .collect();
        // A leaf blends while it fades (`PipelineKey::for_draw`).
        let fading: Vec<PipelineKey> = keys
            .iter()
            .filter(|key| key.leaf)
            .map(|key| key.without_leaf())
            .collect();
        keys.extend(fading);
        // Load order is kept for the first sight of each key: a pre-warm log
        // reads back in the order the scene first needed them.
        let mut seen = std::collections::HashSet::new();
        keys.retain(|key| seen.insert(*key));
        let asks = self.surfaced(Program::Bindless, &keys);
        // The map's key log.
        self.log_asks(asks.iter().copied());
        asks
    }

    /// The pipelines that a record draws `states` with under the surfaces that
    /// are on now, and `pair`'s in the OIT pair pass of its subpass.
    pub(crate) fn drawn_slots<'a>(
        &self,
        states: impl Iterator<Item = PartState<'a>>,
        pair: Option<(PairState<'a>, usize)>,
    ) -> Vec<SlotKey> {
        let on = |program: Program| match self.shadow.surfaces() {
            Some(surfaces) => program.with(surfaces),
            None => program,
        };
        let mut slots: Vec<SlotKey> = states
            .map(|((mesh, blend, depth, cull), band)| {
                let air = crate::world_order::fogs_itself(band);
                let key = mesh.key.for_state(blend, depth, cull, air);
                (on(Program::Bindless), key, self.class)
            })
            .collect();
        slots.extend(pair.map(|((mesh, blend, depth, cull), class)| {
            let key = mesh.key.for_state(blend, depth, cull, true).for_oit();
            (on(Program::BindlessOit), key, class)
        }));
        slots
    }

    /// Has workers build `slots`, those of the pair pass for `pair`.
    ///
    /// # Errors
    ///
    /// As [`MeshPipelines::ready_or_build`].
    pub(crate) fn queue_slots<'a>(
        &self,
        slots: impl Iterator<Item = &'a SlotKey>,
        pair: Option<&vulkano::render_pass::Subpass>,
    ) -> Result<(), RenderError> {
        let pipelines = self.device.mesh_pipelines_shared();
        for &(program, key, _) in slots {
            let subpass = pair.filter(|_| program.is_oit()).unwrap_or(&self.subpass);
            let _ = MeshPipelines::ready_or_build(pipelines, program, key, subpass)?;
        }
        Ok(())
    }

    /// The device's pipelines.
    pub(crate) fn pipelines_held(&self) -> &Arc<MeshPipelines> {
        self.device.mesh_pipelines_shared()
    }

    /// [`MeshPass::prepare_oit_pipelines`] on workers: returns at once.
    ///
    /// # Errors
    ///
    /// As [`MeshPipelines::ready_or_build`].
    pub(crate) fn queue_oit_pipelines<'a>(
        &self,
        parts: impl IntoIterator<Item = PairState<'a>>,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<usize, RenderError> {
        self.queue_for(&self.pair_asks(parts), subpass)
    }

    /// Appends the asks not yet in the key log.
    fn log_asks(&self, asks: impl Iterator<Item = (Program, PipelineKey)>) {
        if let Ok(mut asked) = self.asked.lock() {
            let known: std::collections::HashSet<(Program, PipelineKey)> =
                asked.iter().copied().collect();
            let new: Vec<_> = asks.filter(|a| !known.contains(a)).collect();
            asked.extend(new);
        }
    }

    /// The asks since the last
    /// [`Self::clear_pipeline_log`], as a key log: per ask its program
    /// ([`Program::log_byte`]) then [`PipelineKey::to_log`], in first-ask
    /// order. The OIT pair's asks are in it.
    pub(crate) fn pipeline_log(&self) -> Vec<u8> {
        self.asked.lock().map_or_else(
            |_| Vec::new(),
            |asked| {
                asked
                    .iter()
                    .flat_map(|&(program, key)| {
                        std::iter::once(program.log_byte()).chain(key.to_log())
                    })
                    .collect()
            },
        )
    }

    /// Starts a new key log (a new map).
    pub(crate) fn clear_pipeline_log(&self) {
        if let Ok(mut asked) = self.asked.lock() {
            asked.clear();
        }
    }

    /// Builds `log`'s keys (a [`Self::pipeline_log`] from an earlier load of
    /// the same content) on a detached worker, side by side, while the
    /// caller uploads: the load's own [`Self::prepare_pipelines`] then finds
    /// them built, or waits on the one in flight (the registry builds a key
    /// once). Each ask builds with its logged program, so the weather's
    /// surface twins are the ones the last load used; the OIT pair's asks
    /// need `oit` (the pair subpass) and are skipped without it. Returns how
    /// many asks it starts; unreadable bytes end the log.
    pub(crate) fn prewarm_pipelines(
        &self,
        log: &[u8],
        oit: Option<&vulkano::render_pass::Subpass>,
    ) -> usize {
        let pipelines = Arc::clone(self.device.mesh_pipelines_shared());
        let oit = oit.map(|s| (pipelines.class_of(s), s.clone()));
        let asks: Vec<(Program, PipelineKey)> = log
            .chunks(PipelineKey::LOG_BYTES + 1)
            // An entry whose program is gone (byte 2, the retired OIT
            // front layer, in an older log) is skipped, not the end.
            .filter_map(|entry| {
                let (&program, key) = entry.split_first()?;
                Some((
                    Program::from_log_byte(program)?,
                    PipelineKey::from_log(key)?,
                ))
            })
            .filter(|(program, _)| !program.is_oit() || oit.is_some())
            .collect();
        if asks.is_empty() {
            return 0;
        }
        let main = (self.class, self.subpass.clone());
        let count = asks.len();
        let spawned = std::thread::Builder::new()
            .name("pipeline-prewarm".into())
            .spawn(move || {
                // Best effort: a key that cannot build here fails again, and
                // is reported, at the load's own prepare.
                let _ = super::registry::build_side_by_side(&asks, |&(program, key)| {
                    let (class, subpass) = match (&oit, program.is_oit()) {
                        (Some((class, subpass)), true) => (*class, subpass),
                        _ => (main.0, &main.1),
                    };
                    pipelines
                        .pipeline(program, key, class, subpass, BuildSite::Load)
                        .map(drop)
                });
            });
        if spawned.is_err() {
            return 0;
        }
        count
    }

    /// [`MeshPass::prepare_pipelines`] for the OIT pair pass's `subpass`
    /// (`crate::oit`): the pair pipelines of `parts`, the
    /// draws a record routes into the pair (otherwise built
    /// inside records). Returns the distinct keys asked for.
    ///
    /// # Errors
    ///
    /// As a pipeline build.
    pub(crate) fn prepare_oit_pipelines<'a>(
        &self,
        parts: impl IntoIterator<Item = PairState<'a>>,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<usize, RenderError> {
        self.build_for(&self.pair_asks(parts), subpass)
    }

    /// The pair pass's pipelines for `parts`, each once; in the key log.
    fn pair_asks<'a>(
        &self,
        parts: impl IntoIterator<Item = PairState<'a>>,
    ) -> Vec<(Program, PipelineKey)> {
        let mut seen = std::collections::HashSet::new();
        let keys: Vec<PipelineKey> = parts
            .into_iter()
            .map(|(mesh, blend, depth, cull)| {
                mesh.key.for_state(blend, depth, cull, true).for_oit()
            })
            .filter(|&key| seen.insert(key))
            .collect();
        let asks = self.surfaced(Program::BindlessOit, &keys);
        // The pair's asks join the log.
        self.log_asks(asks.iter().copied());
        asks
    }

    /// [`MeshPass::prepare_pipelines`] for the draws of `parts` in a glow that
    /// lights the world, whose pass is `subpass`, asked for at `site`; returns
    /// also whether workers still build some. In no key log.
    ///
    /// # Errors
    ///
    /// As a pipeline build.
    pub(crate) fn prepare_glow_pipelines<'a>(
        &self,
        parts: impl IntoIterator<Item = (&'a GpuMesh, Option<Blend>, DepthRule, crate::FaceCull)>,
        (subpass, site): (&vulkano::render_pass::Subpass, BuildSite),
    ) -> Result<(usize, bool), RenderError> {
        let mut seen = std::collections::HashSet::new();
        let keys: Vec<PipelineKey> = parts
            .into_iter()
            .map(|(mesh, blend, depth, cull)| mesh.key.for_state(blend, depth, cull, true))
            .filter(|&key| seen.insert(key))
            .collect();
        let asks = self.surfaced(Program::BindlessGlow, &keys);
        if site == BuildSite::Load {
            return Ok((self.build_for(&asks, subpass)?, false));
        }
        let pipelines = self.device.mesh_pipelines_shared();
        let class = pipelines.class_of(subpass);
        let waits = super::registry::ask_all(&asks, site, |&(program, key)| {
            let held =
                super::registry::MeshPipelines::ready_or_build(pipelines, program, key, subpass)?;
            Ok(held.is_none() && pipelines.builds(&(program, key, class)))
        })?;
        Ok((asks.len(), waits))
    }

    /// Has workers build `asks` for `subpass`; returns how many they are.
    fn queue_for(
        &self,
        asks: &[(Program, PipelineKey)],
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<usize, RenderError> {
        let pipelines = self.device.mesh_pipelines_shared();
        for &(program, key) in asks {
            let _ = MeshPipelines::ready_or_build(pipelines, program, key, subpass)?;
        }
        Ok(asks.len())
    }

    /// Builds `asks` for `subpass` with the load; returns how many they are.
    fn build_for(
        &self,
        asks: &[(Program, PipelineKey)],
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<usize, RenderError> {
        let pipelines = self.device.mesh_pipelines();
        let class = pipelines.class_of(subpass);
        super::registry::build_side_by_side(asks, |&(program, key)| {
            pipelines
                .pipeline(program, key, class, subpass, BuildSite::Load)
                .map(drop)
        })?;
        Ok(asks.len())
    }

    /// What pipeline building has cost on this pass's device so far.
    #[must_use]
    pub fn pipeline_stats(&self) -> PipelineStats {
        self.device.pipeline_stats()
    }
}
