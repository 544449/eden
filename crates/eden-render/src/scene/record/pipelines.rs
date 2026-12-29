//! A scene's pipelines: built ahead, logged for the next load, and counted.

use super::passes::{pair_state, stage_states};
use crate::error::RenderError;
use crate::scene::Scene;

impl Scene {
    /// The direct-record reference on the bindless path, for tests
    /// ([`crate::MeshPass::set_direct_record`]).
    #[doc(hidden)]
    pub const fn set_direct_record(&mut self, on: bool) {
        self.pass.set_direct_record(on);
    }

    /// The keys [`Self::prepare_pipelines`] asked
    /// for since [`Self::clear_pipeline_log`], as bytes for a per-map file.
    #[must_use]
    pub fn pipeline_log(&self) -> Vec<u8> {
        self.pass.pipeline_log()
    }

    /// Starts a new key log (a new map's load).
    pub fn clear_pipeline_log(&self) {
        self.pass.clear_pipeline_log();
    }

    /// Builds an earlier load's [`Self::pipeline_log`] on a worker while the
    /// caller uploads; returns how many asks it started. Without the OIT
    /// pair's subpass its asks are skipped
    /// ([`crate::WindowUi::prewarm_pipelines`] passes it).
    pub fn prewarm_pipelines(&self, log: &[u8]) -> usize {
        self.pass.prewarm_pipelines(log, None)
    }

    /// [`Self::prewarm_pipelines`] with the OIT pair's subpass.
    pub(crate) fn prewarm_pipelines_with_oit(
        &self,
        log: &[u8],
        oit: Option<&vulkano::render_pass::Subpass>,
    ) -> usize {
        self.pass.prewarm_pipelines(log, oit)
    }

    /// Builds now every pipeline a record of this scene can ask for, so that
    /// no record builds one. Every part
    /// counts, culled or not: a key that first comes into view mid-flight is
    /// the hitch this removes. Call it after loading a subject and setting
    /// its draw state, on the loading thread. Returns the distinct keys asked
    /// for (built here or already the device's).
    ///
    /// A draw state changed afterwards ([`Scene::set_draw_state`] and its
    /// kin) can ask for a key this did not build;
    /// the record then builds it, and [`crate::PipelineStats::in_record`]
    /// says so.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built.
    pub fn prepare_pipelines(&self) -> Result<usize, RenderError> {
        let particles = self.particles.prepare_pipelines()?;
        let states = self.parts.iter().flat_map(stage_states);
        let parts = self
            .pass
            .prepare_pipelines(states.map(|(_, state)| state))?;
        let glowing = self.prepare_glow_pipelines()?;
        Ok(parts.saturating_add(particles).saturating_add(glowing))
    }

    /// [`Scene::prepare_pipelines`] for the OIT pair pass's `subpass`
    /// (`crate::oit`): every part whose pass 0 is an over blend the pair can
    /// take (`oit_split`), its pair pipeline. Returns the
    /// distinct keys asked for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be built.
    pub(crate) fn prepare_oit_pipelines(
        &self,
        subpass: &vulkano::render_pass::Subpass,
    ) -> Result<usize, RenderError> {
        self.pass.prepare_oit_pipelines(
            self.parts
                .iter()
                .filter_map(pair_state)
                .map(|(_, state)| state),
            subpass,
        )
    }

    /// Whether a record's unprepared pipeline is built on a worker, the draw
    /// skipped until it is ready (`MeshPass::set_async_builds`): the window's
    /// scene, not a one-frame shot's.
    pub fn set_async_pipelines(&mut self, on: bool) {
        self.pass.set_async_builds(on);
        self.particles.set_async_pipelines(on);
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_background(on);
        }
    }

    /// What pipeline building has cost on this scene's device so far
    /// ([`crate::RenderDevice::pipeline_stats`]).
    #[must_use]
    pub fn pipeline_stats(&self) -> crate::PipelineStats {
        self.pass.pipeline_stats()
    }
}
