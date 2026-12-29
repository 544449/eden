//! A map shown while its pipelines are still being built: each part is hidden
//! until everything it is drawn with is there, then comes in whole. Eden's own.

use vulkano::render_pass::Subpass;

use super::{
    Scene, SubjectPart,
    record::{Asked, pair_state, stage_states},
};
use crate::error::RenderError;

impl SubjectPart {
    /// Whether the part is hidden, and casts nothing, while workers build
    /// what it is drawn with.
    pub(super) fn waits(&self) -> bool {
        self.dx9s_waits() || !self.stage_waits.is_empty()
    }
}

impl Scene {
    /// [`Scene::prepare_pipelines`] and [`Scene::prepare_oit_pipelines`] (for
    /// `pair`'s subpass) on workers, for a window: returns at once, and each
    /// part waits for the pipelines a record draws it with now, which are
    /// built first. A glow asks for its own when it is drawn
    /// ([`Scene::glow_can_light`]). Returns how many were asked for.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a pipeline cannot be asked for.
    pub(crate) fn queue_pipelines(&mut self, pair: Option<&Subpass>) -> Result<usize, RenderError> {
        let held = std::sync::Arc::clone(self.pass.pipelines_held());
        let pair_class = pair.map(|pair| held.class_of(pair));
        let mut waits = Vec::with_capacity(self.parts.len());
        for part in &self.parts {
            // Its first passes are the translated ones: only what follows them
            // is the stage program's.
            let translated = self.dx9s_on
                && part.instances.is_empty()
                && !(part.dx9s.is_empty() && part.dx9s_pending.is_empty());
            let now = if translated {
                Asked::Behind
            } else {
                Asked::Stage
            };
            let drawn = stage_states(part).filter(|&(asked, _)| asked == now);
            let half = pair_state(part)
                .filter(|&(asked, _)| asked == now)
                .and_then(|(_, state)| pair_class.map(|class| (state, class)));
            let mut slots = self.pass.drawn_slots(drawn.map(|(_, state)| state), half);
            let _ = held.retain_missing(&mut slots);
            waits.push(slots);
        }
        let mut seen = std::collections::HashSet::new();
        let first = waits.iter().flatten().filter(|slot| seen.insert(**slot));
        self.pass.queue_slots(first, pair)?;
        let states = self.parts.iter().flat_map(stage_states);
        let mut asked = self.pass.queue_pipelines(states.map(|(_, state)| state))?;
        if let Some(pair) = pair {
            let states = self.parts.iter().filter_map(pair_state);
            let states = states.map(|(_, state)| state);
            asked = asked.saturating_add(self.pass.queue_oit_pipelines(states, pair)?);
        }
        asked = asked.saturating_add(self.particles.queue_pipelines()?);
        for (part, waits) in self.parts.iter_mut().zip(waits) {
            part.stage_waits = waits;
        }
        self.recount_waiting();
        let _ = self.casters.take();
        self.placements_changed();
        Ok(asked)
    }

    /// The parts that wait for stage pipelines ([`Scene::queue_pipelines`]):
    /// those whose last one is built are drawn from here on. One whose build
    /// failed stays hidden, for the passes left would be drawn without it, and
    /// is not waited for. Once per record.
    pub(super) fn poll_stage(&mut self) {
        if self.stage_waiting == 0 {
            return;
        }
        let held = std::sync::Arc::clone(self.pass.pipelines_held());
        // No build has ended since the last look: every part still waits.
        let ended = held.ended();
        if self.stage_ended == Some(ended) {
            return;
        }
        let (mut waiting, mut came_in) = (0_usize, 0_usize);
        for part in self
            .parts
            .iter_mut()
            .filter(|part| !part.stage_waits.is_empty())
        {
            let failed = held.retain_missing(&mut part.stage_waits);
            if part.stage_waits.is_empty() {
                came_in = came_in.saturating_add(usize::from(!part.dx9s_waits()));
            } else if !failed {
                waiting = waiting.saturating_add(1);
            }
        }
        self.stage_waiting = waiting;
        self.stage_ended = Some(ended);
        if came_in > 0 {
            self.came_in = self.came_in.saturating_add(came_in);
            let _ = self.casters.take();
            self.placements_changed();
        }
    }

    /// Counts the parts that wait again: some were removed or began to.
    pub(super) fn recount_waiting(&mut self) {
        let waiting = |of: fn(&SubjectPart) -> bool| self.parts.iter().filter(|p| of(p)).count();
        (self.dx9s_waiting, self.stage_waiting) = (
            waiting(|part| !part.dx9s_pending.is_empty()),
            waiting(|part| !part.stage_waits.is_empty()),
        );
        (self.dx9s_landed, self.stage_ended) = (None, None);
    }

    /// No part waits for a stage pipeline: those of the subpass before are not
    /// what it is drawn with now.
    pub(super) fn forget_stage_waits(&mut self) {
        for part in &mut self.parts {
            part.stage_waits = Vec::new();
        }
        self.recount_waiting();
        let _ = self.casters.take();
        self.placements_changed();
    }

    /// How many waits for workers' builds are left: 0 once every part that can
    /// be drawn is. A part that waits for both kinds of passes counts twice.
    #[must_use]
    pub const fn parts_waiting(&self) -> usize {
        self.dx9s_waiting.saturating_add(self.stage_waiting)
    }

    /// Test hook: how many pipelines `part` waits for.
    #[cfg(test)]
    pub(crate) fn stage_waits_of(&self, part: super::types::PartId) -> Option<usize> {
        self.part(part).map(|part| part.stage_waits.len())
    }

    /// Test hook: the builds `part` waits for count as failed.
    #[cfg(test)]
    pub(crate) fn fail_stage(&self, part: super::types::PartId) {
        if let Some(part) = self.part(part) {
            self.pass.pipelines_held().fail(&part.stage_waits);
        }
    }

    /// How many hidden parts the last record found built and drew.
    #[must_use]
    pub const fn parts_came_in(&self) -> usize {
        self.came_in
    }
}
