//! Where a drawn agent is this frame: its poses, action points and link
//! frames.

use super::{
    AgentModel, AgentPose, AgentScene, PaletteRows, cloth, drawn_pose, ghost, link, placed_points,
};

impl AgentScene {
    /// Where agent `id`'s action point `point` stands under
    /// this frame's pose (game world); `None` when the agent, its skeleton or
    /// the point is missing (the model link then links nothing).
    #[must_use]
    pub fn point(&self, id: u32, point: u32) -> Option<[f32; 3]> {
        let rows = self.point_frame(id, point)?;
        Some([rows[0][3], rows[1][3], rows[2][3]])
    }

    /// Every action point `point` of agent `id`, in world space, under the
    /// frame it is drawn at (a placed ghost's, a linked item's link frame,
    /// else its placement): a
    /// streak's two edges (`streak::STREAK_POINT`).
    #[must_use]
    pub fn points(&self, id: u32, point: u32) -> Vec<[f32; 3]> {
        let Some(held) = self.agents.get(&id) else {
            return Vec::new();
        };
        let Some(model) = self.model(held.model) else {
            return Vec::new();
        };
        let Some(skeleton) = model.skeleton() else {
            return Vec::new();
        };
        let at = |frame: ghost::LinkFrame, tick: Option<i32>| {
            model.action_point_frames_at(
                tick.unwrap_or_else(|| model.rest_vis_tick()),
                eden_assets::model::PoseMatrix { rows: frame },
            )
        };
        let frames = match (held.placed, held.link.as_ref()) {
            (Some((frame, tick)), _) => at(frame, tick),
            // A linked item (a weapon) at its link's frame this step.
            (None, Some(link)) => match link.frame {
                Some(frame) => at(frame, link.clock.tick()),
                None => return Vec::new(),
            },
            (None, None) => placed_points(model, held),
        };
        skeleton
            .action_points()
            .iter()
            .zip(frames)
            .filter(|(p, _)| p.id == point)
            .map(|(_, f)| [f.rows[0][3], f.rows[1][3], f.rows[2][3]])
            .collect()
    }

    /// [`Self::point`]'s whole frame: the owning bone's world rotation and
    /// scale, translated to the point. This is the transform
    /// the model's action points give a
    /// model linked there (translate to `localPos`, then
    /// the model's world transform `(child, 0)`).
    #[must_use]
    pub fn point_frame(&self, id: u32, point: u32) -> Option<ghost::LinkFrame> {
        let held = self.agents.get(&id)?;
        let model = self.model(held.model)?;
        let skeleton = model.skeleton()?;
        let at = skeleton
            .action_points()
            .iter()
            .position(|p| p.id == point)?;
        let frames = placed_points(model, held);
        Some(frames.get(at)?.rows)
    }

    /// The frame a model linked at agent `id`'s link `link` ([`link`]) is
    /// drawn under: the link's action point frame ([`Self::point_frame`])
    /// with the item's own scale (the model scale `(item, link_scale)`) under
    /// it. `None` when the point is missing (the model link links nothing).
    ///
    /// Assumed: the child's scale applies in its own space, under the point
    /// frame, as an agent's under its placement.
    #[must_use]
    pub fn link_frame(&self, id: u32, link: usize) -> Option<ghost::LinkFrame> {
        let point = *link::LINK_POINTS.get(link)?;
        self.scaled_link_frame(id, self.point_frame(id, point)?)
    }

    /// [`Self::link_frame`] from agent `id`'s point frame `rows`, already
    /// evaluated.
    pub(super) fn scaled_link_frame(
        &self,
        id: u32,
        mut rows: ghost::LinkFrame,
    ) -> Option<ghost::LinkFrame> {
        let held = self.agents.get(&id)?;
        let model = self.model(held.model)?;
        let scale = link::link_scale(
            model.preferred_link_scale(),
            held.placement.scale,
            model.link_cylinder(),
        );
        for row in &mut rows {
            for axis in row.iter_mut().take(3) {
                *axis *= scale;
            }
        }
        Some(rows)
    }

    /// [`Self::link_frame`] as the link loop of the model animate
    /// leaves it for a child whose skeleton class flags
    /// are `class_flags` ([`link::child_frame`]): a `0x40` / `0x80` child
    /// is drawn at its agent's position / under its agent's frame, the
    /// identity dropping the link scale.
    #[must_use]
    pub fn child_link_frame(
        &self,
        id: u32,
        link: usize,
        class_flags: u32,
    ) -> Option<ghost::LinkFrame> {
        let rows = self.link_frame(id, link)?;
        let held = self.agents.get(&id)?;
        Some(link::child_frame(class_flags, rows, &held.placement))
    }

    /// Linked item `id`'s pose this frame ([`Self::set_link`]): under its
    /// link's frame at its own clock, its cloth placed by its simulation.
    /// `None` when it is not linked or its agent's point is missing.
    #[must_use]
    pub fn link_pose(&self, id: u32) -> Option<AgentPose> {
        let held = self.agents.get(&id)?;
        let link = held.link.as_ref()?;
        let model = self.model(held.model)?;
        let root = eden_assets::model::PoseMatrix { rows: link.frame? };
        let mut palettes =
            model.palettes_at_root_viewed(link.clock.tick(), root, self.view.as_ref());
        place_cloths(model, &held.cloths, &mut palettes);
        Some(AgentPose {
            palettes,
            bounds: model.world_bounds_at(root),
        })
    }

    /// Where agent `id`'s model sound started by model instance `instance`
    /// (`ModelSound::local`) is this frame: `local` under the agent's
    /// root (a held item's: its frame in the hand), as the client's instance
    /// places its sounds every frame. `None`
    /// when the agent is gone or holds another instance now (respawned, or
    /// its model swapped): that instance, and its sounds, are gone.
    #[must_use]
    pub fn sound_root(&self, id: u32, instance: u32, local: [f32; 3]) -> Option<[f32; 3]> {
        self.agents
            .get(&id)
            .filter(|held| held.instance == instance)
            .map(
                |held| match held.link.as_ref().and_then(|link| link.frame) {
                    // A held item's sound stays at the item in the hand.
                    Some(rows) => eden_assets::model::PoseMatrix { rows }.transform_point(local),
                    None => held.placement.root().transform_point(local),
                },
            )
    }

    /// Agent `id`'s pose this frame.
    #[must_use]
    pub fn pose(&self, id: u32) -> Option<AgentPose> {
        let held = self.agents.get(&id)?;
        let model = self.model(held.model)?;
        let mut pose = drawn_pose(model, held, self.view.as_ref());
        place_cloths(model, &held.cloths, &mut pose.palettes);
        Some(pose)
    }

    /// Agent `id`'s pose at `tick` instead of its animator's: for an instance
    /// whose clock is its own, a ghost (`ghost::Ghost::tick`).
    #[must_use]
    pub fn pose_at(&self, id: u32, tick: Option<i32>) -> Option<AgentPose> {
        let held = self.agents.get(&id)?;
        let model = self.model(held.model)?;
        let root = held.placement.root();
        Some(AgentPose {
            palettes: model.palettes_at_root_viewed(tick, root, self.view.as_ref()),
            bounds: model.world_bounds(&held.placement),
        })
    }

    /// [`Self::pose_at`] under `frame` instead of the placement: a ghost
    /// linked at an agent's action point ([`Self::point_frame`]).
    #[must_use]
    pub fn pose_at_frame(
        &self,
        id: u32,
        tick: Option<i32>,
        frame: ghost::LinkFrame,
    ) -> Option<AgentPose> {
        let held = self.agents.get(&id)?;
        let model = self.model(held.model)?;
        let root = eden_assets::model::PoseMatrix { rows: frame };
        Some(AgentPose {
            palettes: model.palettes_at_root_viewed(tick, root, self.view.as_ref()),
            bounds: model.world_bounds_at(root),
        })
    }
}

/// A cloth part is placed vertex by vertex by its simulation.
fn place_cloths(model: &AgentModel, cloths: &[cloth::ClothSim], palettes: &mut [Vec<PaletteRows>]) {
    for ((part, record), sim) in model.cloths().iter().zip(cloths) {
        if let Some(palette) = palettes.get_mut(*part) {
            *palette = sim.part_palette(record, palette);
        }
    }
}
