//! An agent off the screen is not posed (a scheduling cut with no visible
//! effect): evaluating every agent's skeleton and palettes each frame, drawn or
//! not, costs a large part of the frame.
//!
//! The client animates the agents its cull partition keeps
//! (culled on the map's visibility from the camera); Eden keeps a pose
//! wherever the camera could see the agent, with room to spare: an agent is
//! posed when its box now, or the box its last pose left in the scene, grown by
//! [`MARGIN`], meets the view frustum. An agent skipped keeps its last palette
//! (off the screen by that rule) and its last pose for the pick. Its linked
//! items follow it. Ghosts are always posed.
//!
//! The margin covers what draws an agent outside its own box: a sun shadow
//! thrown into the view, a water reflection near the view's edge, an
//! accurate client shadow's rectangle (`R + H·cot` ≤ 150 + 200·cot 40°).
//!
//! **The client's working set** ([`Live::cull_working_set`], ported): an
//! agent out of it this frame steps no cloth and no particles.
//! A culled character only advances its time (its linked items hold), and a
//! culled gadget animates nothing. A kept agent animates in full. The set is
//! `MapVis::working_cells` at the agent level: 768-unit cells within 7 of the
//! eye's, through the horizon planes masked by the view's top-down footprint,
//! as the visibility pass builds them. So an agent behind the camera is culled,
//! and one just off the screen's edge, in a cell the view reaches, is kept (a
//! coarser test than Eden's pose cut above). A culled cape or cloud holds its
//! last state and steps on from it when kept again (the client reseeds cloth
//! only at creation).

use std::collections::BTreeSet;

use eden_client::agent_model::AgentPose;
use eden_client::map_content::vis::{MapVis, WorkingCells};
use eden_client::pick::PickCamera;

use super::{GHOST_ID_BASE, Live, link_of};

impl Live {
    /// Marks each agent out of the client's working set this frame
    /// (`set`: this frame's kept cells) culled in the world: its cloth and
    /// particles hold ([`eden_client::agent_model::AgentScene::set_culled`]).
    /// Each is binned at its position with `scale ×` the radius of the model's
    /// bounding cylinder. A linked item takes its agent's; a ghost (not
    /// partitioned) is kept. `None` (the horizon cull off, the eye under its
    /// terrain, or no sweep yet): every agent kept.
    pub(super) fn cull_working_set(&mut self, set: Option<(&MapVis, &WorkingCells)>) {
        let ids: Vec<u32> = self.world.agents().map(|(id, _)| id).collect();
        let mut culled = BTreeSet::new();
        // Agents come before their links in id order.
        for id in ids {
            let out = if let Some((agent, _)) = link_of(id) {
                culled.contains(&agent)
            } else if id >= GHOST_ID_BASE {
                false
            } else {
                set.zip(self.world.placement(id))
                    .is_some_and(|((vis, set), (placement, index))| {
                        let radius = self
                            .world
                            .model(index)
                            .map_or(0.0, |model| model.pick_cylinder().radius);
                        let at = [placement.position[0], placement.position[1]];
                        !vis.agent_cells(at, radius * placement.scale)
                            .is_some_and(|cells| set.holds(cells))
                    })
            };
            if out {
                culled.insert(id);
            }
            self.world.set_culled(id, out);
        }
    }

    /// Whether `id` keeps its last pose this frame: an agent whose box now
    /// and whose last posed box are both out of view ([`in_view`] with
    /// [`MARGIN`]), or a linked item of one (`skipped` holds this frame's
    /// skipped agents; agents come before their links in id order). A ghost,
    /// an agent never posed, or a frame with no camera: posed.
    pub(super) fn pose_skipped(
        &self,
        id: u32,
        last: &eden_core::ids::IdMap<AgentPose>,
        skipped: &mut eden_core::ids::IdSet,
    ) -> bool {
        if let Some((agent, _)) = link_of(id) {
            return skipped.contains(&agent);
        }
        if id >= GHOST_ID_BASE {
            return false;
        }
        let (Some(camera), Some(previous)) = (self.camera_view.as_ref(), last.get(&id)) else {
            return false;
        };
        let now = self
            .world
            .placement(id)
            .and_then(|(placement, index)| Some(self.world.model(index)?.world_bounds(&placement)));
        let seen = |bounds| in_view(camera, bounds, MARGIN);
        let skip = !seen(previous.bounds) && now.is_none_or(|bounds| !seen(bounds));
        if skip {
            skipped.insert(id);
        }
        skip
    }
}

/// World units every box is grown by before the frustum test.
pub(super) const MARGIN: f32 = 600.0;

/// Whether the box `(min, max)`, grown by `margin`, may be seen by
/// `camera`: `false` only when all eight corners lie outside one of the
/// frustum's side planes or behind the eye. `true` for a camera that will
/// not build a view.
pub(super) fn in_view(camera: &PickCamera, (min, max): ([f32; 3], [f32; 3]), margin: f32) -> bool {
    let Some(view) = camera.view() else {
        return true;
    };
    let tan_y = (camera.fov_y_radians * 0.5).tan();
    let tan_x = tan_y * camera.aspect;
    if !(tan_x.is_finite() && tan_y.is_finite()) {
        return true;
    }
    let lo = min.map(|v| v - margin);
    let hi = max.map(|v| v + margin);
    let [right, up, forward] = view.rows;
    let apply = |row: [f32; 4], p: [f32; 3]| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3];
    // Per plane: whether every corner is outside it.
    let mut outside = [true; 5];
    for x in [lo[0], hi[0]] {
        for y in [lo[1], hi[1]] {
            for z in [lo[2], hi[2]] {
                let p = [x, y, z];
                let (vx, vy, vz) = (apply(right, p), apply(up, p), apply(forward, p));
                let tests = [
                    vz <= 0.0,
                    vx > vz * tan_x,
                    -vx > vz * tan_x,
                    vy > vz * tan_y,
                    -vy > vz * tan_y,
                ];
                for (all, out) in outside.iter_mut().zip(tests) {
                    *all &= out;
                }
            }
        }
    }
    !outside.iter().any(|&all| all)
}

#[cfg(test)]
mod tests {
    use super::in_view;
    use eden_client::pick::PickCamera;

    /// Looking along `+X` from the origin, game up `−Z`.
    fn camera() -> PickCamera {
        PickCamera {
            eye: [0.0; 3],
            target: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: 1.0,
            aspect: 1.5,
            far: 48_000.0,
        }
    }

    fn cube(at: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        (at.map(|v| v - 10.0), at.map(|v| v + 10.0))
    }

    #[test]
    fn a_box_ahead_is_seen_and_one_behind_or_aside_is_not() {
        let c = camera();
        assert!(in_view(&c, cube([500.0, 0.0, 0.0]), 0.0));
        assert!(!in_view(&c, cube([-500.0, 0.0, 0.0]), 0.0), "behind");
        assert!(
            !in_view(&c, cube([500.0, 5000.0, 0.0]), 0.0),
            "far to the side"
        );
        assert!(!in_view(&c, cube([500.0, 0.0, -5000.0]), 0.0), "far above");
    }

    /// The schedule: an agent whose last pose is behind the camera (and
    /// which has no placement now) keeps it, and so do its linked items; one
    /// ahead, a ghost, and an agent never posed are posed.
    #[test]
    fn an_agent_out_of_view_and_its_links_keep_their_pose() {
        use eden_client::agent_model::AgentPose;

        let mut live = super::Live {
            camera_view: Some(camera()),
            ..super::Live::default()
        };
        let pose = |at: [f32; 3]| AgentPose {
            palettes: Vec::new(),
            bounds: cube(at),
        };
        let last: eden_core::ids::IdMap<AgentPose> =
            [(5, pose([-900.0, 0.0, 0.0])), (6, pose([900.0, 0.0, 0.0]))]
                .into_iter()
                .collect();
        let mut skipped = eden_core::ids::IdSet::new();
        assert!(live.pose_skipped(5, &last, &mut skipped), "behind the eye");
        assert!(!live.pose_skipped(6, &last, &mut skipped), "ahead");
        assert!(!live.pose_skipped(7, &last, &mut skipped), "never posed");
        let link = super::super::link_agent_id(5, 1).expect("a link id");
        assert!(live.pose_skipped(link, &last, &mut skipped), "its agent's");
        let other_link = super::super::link_agent_id(6, 0).expect("a link id");
        assert!(!live.pose_skipped(other_link, &last, &mut skipped));
        assert!(!live.pose_skipped(super::GHOST_ID_BASE + 1, &last, &mut skipped));
        live.camera_view = None;
        assert!(
            !live.pose_skipped(5, &last, &mut eden_core::ids::IdSet::new()),
            "no camera"
        );
    }

    #[test]
    fn the_margin_keeps_a_box_just_outside() {
        let c = camera();
        // Just past the right edge at 500 ahead (tan 0.5 * 1.5 ≈ 0.82 → 410).
        let beside = cube([500.0, 460.0, 0.0]);
        assert!(!in_view(&c, beside, 0.0));
        assert!(in_view(&c, beside, 100.0));
    }
}
