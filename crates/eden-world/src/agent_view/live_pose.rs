//! The drawn agents' posing frame and its reports: the pose pass, the scatter report, a slow step's report.

use super::offline_set::{AGENTS_SCATTER_ENV, SCATTER_REPORT_FRAMES};
use super::{
    AgentStages, GHOST_ID_BASE, Live, PoseJob, SLOW_AGENT_FRAME, ScenePool, link_of, timing_reports,
};

impl Live {
    /// Every drawn agent posed into `scene`, each pose kept for the next
    /// frame's pick ([`Live::agent_targets`]); `true` when the scene had
    /// dropped a part (the caller starts the drawn set again).
    #[allow(clippy::similar_names, reason = "the pose and what it posed")]
    pub(super) fn pose_frame(&mut self, scene: &mut eden_render::Scene) -> bool {
        let ids: Vec<u32> = self.world.agents().map(|(id, _)| id).collect();
        let mut stale = false;
        let mut last = std::mem::take(&mut self.drawn_poses);
        // Id-indexed (`eden_core::ids`).
        let mut drawn = eden_core::ids::IdMap::new();
        // An agent off the screen keeps its last pose (`pose_cull`).
        let mut skipped = eden_core::ids::IdSet::new();
        let poseable = ids
            .iter()
            .filter(|&&id| link_of(id).is_none() && id < GHOST_ID_BASE)
            .count();
        // What each agent poses from is picked here, the
        // posing runs on the workers, and the results are applied in id order.
        let mut jobs = Vec::with_capacity(ids.len());
        for id in ids {
            if self.pose_skipped(id, &last, &mut skipped) {
                if let Some(pose) = last.remove(&id) {
                    drawn.insert(id, pose);
                }
                continue;
            }
            // A ghost poses at its own sequence clock, an agent at its state's,
            // a linked item at its own under its agent's link frame
            // (`AgentScene::link_pose`).
            let job = match (self.ghost_of(id), link_of(id)) {
                (Some(ghost), _) => PoseJob::ghost(ghost),
                (None, Some(_)) => PoseJob::LinkAnimated,
                (None, None) => PoseJob::Agent,
            };
            jobs.push((id, job));
        }
        let pool = scene.prepare_workers().map(ScenePool);
        let workers = pool
            .as_ref()
            .map(|pool| -> &dyn eden_client::agent_model::workers::AgentWorkers { pool });
        let world = &self.world;
        let posing = std::time::Instant::now();
        let poses = eden_client::agent_model::workers::map_on(workers, &jobs, |&(id, job)| {
            job.pose(world, id)
        });
        let applying = std::time::Instant::now();
        if let Some(t) = self.stage_times.pose_parts.get_mut(1) {
            *t = t.saturating_add(applying.saturating_duration_since(posing));
        }
        for (&(id, _), pose) in jobs.iter().zip(poses) {
            if let Some(pose) = pose {
                // An emitter-only model (a condition aura) has no part to
                // pose: none posed is stale only for a model with parts.
                let has_parts = self
                    .world
                    .placement(id)
                    .and_then(|(_, index)| self.world.model(index))
                    .is_some_and(|model| !model.is_empty());
                let posed = self.layer.pose(scene, id, &pose.palettes, pose.bounds);
                stale |= has_parts && posed == 0;
                self.sibling_bounds(scene, id, &pose.palettes);
                self.place_glows(id, &pose.palettes);
                if id < GHOST_ID_BASE {
                    drawn.insert(id, pose);
                }
            }
        }
        if let Some(t) = self.stage_times.pose_parts.get_mut(2) {
            *t = t.saturating_add(applying.elapsed());
        }
        self.drawn_poses = drawn;
        self.scatter_report(poseable, skipped.len());
        stale
    }

    /// Each drawn agent's geoset LOD from the eye `eye`, by the model state
    /// update's distance rule ([`eden_client::map_content::detail::model_lod_for`]):
    /// only with maximum detail off, else every part at LOD 0. Its distance is
    /// its placement's (a linked item takes its agent's) and its cylinder its
    /// model's bounding cylinder 0.
    pub(super) fn lod_frame(&mut self, scene: &mut eden_render::Scene, [ex, ey, ez]: [f32; 3]) {
        use eden_client::map_content::detail;
        let on = detail::max_detail();
        if on && !self.layer.reduced() {
            return;
        }
        let ids: Vec<u32> = self.world.agents().map(|(id, _)| id).collect();
        for id in ids {
            let at = link_of(id).map_or(id, |(agent, _)| agent);
            let lod = self
                .world
                .placement(at)
                .zip(self.world.placement(id))
                .and_then(|((placement, _), (_, index))| {
                    let cylinder = self.world.model(index)?.link_cylinder();
                    let [x, y, z] = placement.position;
                    let [dx, dy, dz] = [x - ex, y - ey, z - ez];
                    let distance_sq = dx * dx + dy * dy + dz * dz;
                    let size = (cylinder.radius, cylinder.top - cylinder.bottom);
                    Some(detail::model_lod_for(on, distance_sq, size))
                })
                .unwrap_or(0);
            self.layer.set_lod(scene, id, lod);
            self.world.set_cloth_lod(id, usize::from(lod));
        }
        if on {
            self.layer.clear_reduced();
        }
    }

    /// `EDEN_AGENTS_SCATTER`: every [`SCATTER_REPORT_FRAMES`] frames, the
    /// agents the view holds (`pose_cull` kept vs culled) and the world's body
    /// counts.
    pub(super) fn scatter_report(&mut self, poseable: usize, culled: usize) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        static FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if !*ON.get_or_init(|| std::env::var_os(AGENTS_SCATTER_ENV).is_some()) {
            return;
        }
        let frame = FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !frame.is_multiple_of(SCATTER_REPORT_FRAMES) {
            return;
        }
        let Some(set) = self.synthetic.as_ref() else {
            return;
        };
        let stats = set.world_stats();
        eden_base::report(&format_args!(
            "{AGENTS_SCATTER_ENV} report: {} kept, {culled} culled of {poseable} agents; body stops {}, body asserts {}",
            poseable.saturating_sub(culled),
            stats.body_stops,
            stats.body_asserts
        ));
    }

    /// With `EDEN_FRAME_TIMING=1`, one line for an agent frame (the stage
    /// times since `before`) over [`SLOW_AGENT_FRAME`].
    pub(super) fn report_slow_step(&self, before: AgentStages) {
        let now = self.stage_times;
        let advance = now.advance.saturating_sub(before.advance);
        let pick = now.pick.saturating_sub(before.pick);
        let sync = now.sync.saturating_sub(before.sync);
        let pose = now.pose.saturating_sub(before.pose);
        let steps = now.footsteps.saturating_sub(before.footsteps);
        let total = advance
            .saturating_add(pick)
            .saturating_add(sync)
            .saturating_add(pose);
        if total <= SLOW_AGENT_FRAME || !timing_reports() {
            return;
        }
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        eden_base::report(&format_args!(
            "slow agent frame {:.2} ms: advance {:.2}, pick {:.2}, sync {:.2}, pose {:.2} (of it \
             footsteps {:.2}) ({} agents drawn)",
            ms(total),
            ms(advance),
            ms(pick),
            ms(sync),
            ms(pose),
            ms(steps),
            self.drawn_poses.len()
        ));
    }
}
