//! Where a posed model's action points and clouds stand.

use eden_assets::model::{GroupTable, Pose, PoseMatrix, Skeleton, Transform, owners_from_flags};
use eden_particles::EmitterTransform;

use super::super::Placement;
use super::super::clouds::{CloudFrames, ModelCloud};
use super::super::sequences::AgentAnimator;
use super::{AgentModel, Lookup};

impl AgentModel {
    /// One past the largest transform id the geosets name: the slot a cloud with a
    /// negative slot field is drawn under ([`super::super::clouds::CloudSlots`]). Over
    /// the parts Eden keeps.
    ///
    /// The clouds count too: a cloud's slot plus 1, and at least 1 when a
    /// cloud's slot is -1. So a model with no geoset and a -1 cloud (the wading
    /// effect 42631) draws it under slot 1, not slot 0 (the root).
    #[must_use]
    pub fn cloud_default_slot(&self) -> usize {
        let geosets = self
            .groups
            .iter()
            .flat_map(GroupTable::transform_ids)
            .map(|id| usize::try_from(id.0).map_or(usize::MAX, |id| id.saturating_add(1)));
        let clouds = self.clouds.iter().map(ModelCloud::default_slot_floor);
        geosets.chain(clouds).max().unwrap_or(0)
    }

    /// Each skeleton action point's world frame under `animator` and
    /// `placement`, by point index: an emitter's transform
    /// (the action points: the owner bone's world rotation, translated to
    /// `W · (pivot + local)`, `eden_assets::model::action_points`).
    /// During a cross-fade the points ride the blended pose, as the
    /// client's are read inside the geometry animate.
    #[must_use]
    pub fn action_point_frames(
        &self,
        animator: &AgentAnimator,
        placement: &Placement,
    ) -> Vec<EmitterTransform> {
        self.placed_pose(animator, placement)
            .map_or_else(Vec::new, |pose| self.action_points_of(&pose))
    }

    /// The pose [`Self::action_point_frames`] and [`Self::cloud_frames_at`]
    /// read: world space under `placement`, no view, blended during a
    /// cross-fade. `None` where they would give nothing.
    pub(in crate::agent_model) fn placed_pose(
        &self,
        animator: &AgentAnimator,
        placement: &Placement,
    ) -> Option<Pose> {
        let posed = self.skeleton_for(animator.sequence())?;
        let root = placement.root();
        if let (Some(tick), Some((old, weight))) = (animator.tick(), animator.blend())
            && let Some(outgoing) = self.skeleton_for(animator.outgoing_sequence())
        {
            let clips = super::super::blend::Clips {
                current: (&posed, tick),
                outgoing: (&outgoing, old),
                weight,
            };
            return super::super::blend::blended_pose_placed(&clips, root).ok();
        }
        Pose::at_tick_viewed(&posed, animator.tick().unwrap_or(i32::MIN), root, None).ok()
    }

    /// [`AgentModel::action_point_frames`] at sequence time `tick` under the
    /// placement matrix `root` (a map prop's).
    #[must_use]
    pub fn action_point_frames_at(&self, tick: i32, root: PoseMatrix) -> Vec<EmitterTransform> {
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        self.action_point_frames_on(&skeleton, tick, root)
    }

    /// [`Self::action_point_frames_at`] and [`Self::cloud_frames_at`] of a
    /// map prop out of one pose: slot 0 holds the placement `root`.
    #[must_use]
    pub fn points_and_cloud_frames_at(
        &self,
        tick: i32,
        root: PoseMatrix,
    ) -> (Vec<EmitterTransform>, Option<CloudFrames>) {
        let Some(skeleton) = self.skeleton() else {
            return (Vec::new(), None);
        };
        let Ok(pose) = Pose::at_tick_viewed(&skeleton, tick, root, None) else {
            return (Vec::new(), None);
        };
        let points = self.action_points_of(&pose);
        let frames = self.cloud_frames_with(&pose, &root.rows, &points);
        (points, frames)
    }

    /// Whether some cloud lives in a slot that holds a matrix
    /// ([`super::super::clouds::world_slot`]: one a transform writes, or slot 0, the
    /// model's placement), moving or not: its particles then move, turn and
    /// scale with it. A cloud under no transform lives in world space.
    #[must_use]
    pub fn clouds_ride(&self) -> bool {
        let Some(skeleton) = self.skeleton() else {
            return false;
        };
        let bones = skeleton.transforms().iter();
        let written = bones.filter(|bone| !bone.is_ancestor_only()).count().max(1);
        let default_slot = self.cloud_default_slot();
        self.clouds
            .iter()
            .any(|cloud| !cloud.spawns_on_vertices() && cloud.slots(default_slot).draw < written)
    }

    /// Where action point `id` (its first in table order)
    /// stands at rest at the model origin (the action coords, as
    /// `CharacterGeometry::action_point`); `None` without a skeleton or the
    /// point. A UI card's camera target.
    #[must_use]
    pub fn rest_point(&self, id: u32) -> Option<[f32; 3]> {
        let at = self.point_index(id)?;
        point_of(
            &self.action_point_frames_at(i32::MIN, PoseMatrix::IDENTITY),
            at,
        )
    }

    /// [`Self::rest_point`] at `tick` of `sequence`: where the character model
    /// finds the action point on the animated model (a card
    /// camera's target).
    #[must_use]
    pub fn point_on_sequence(&self, sequence: u32, tick: i32, id: u32) -> Option<[f32; 3]> {
        let at = self.point_index(id)?;
        let posed = self.skeleton_for(Some(sequence))?;
        let frames = self.action_point_frames_on(&posed, tick, PoseMatrix::IDENTITY);
        point_of(&frames, at)
    }

    /// Action point `id`'s first index in table order.
    fn point_index(&self, id: u32) -> Option<usize> {
        let skeleton = self.skeleton()?;
        let points = skeleton.action_points();
        points.iter().position(|p| p.id == id)
    }

    /// The action points of the model's own skeleton under a pose evaluated
    /// on `posed` (the sequence's skeleton, [`Self::skeleton_for`]).
    fn action_point_frames_on(
        &self,
        posed: &Skeleton<'_>,
        tick: i32,
        root: PoseMatrix,
    ) -> Vec<EmitterTransform> {
        let Ok(pose) = Pose::at_tick_viewed(posed, tick, root, None) else {
            return Vec::new();
        };
        self.action_points_of(&pose)
    }

    /// The action points of the model's own skeleton, then a composite's
    /// emitter points, under a world-space `pose`.
    pub(in crate::agent_model) fn action_points_of(&self, pose: &Pose) -> Vec<EmitterTransform> {
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        let transforms = skeleton.transforms();
        let points = skeleton.action_points();
        let Ok(owners) = owners_from_flags(transforms.iter().map(Transform::flags), points.len())
        else {
            return Vec::new();
        };
        let world = pose.world_matrices();
        let place = |owner: usize, [lx, ly, lz]: [f32; 3]| {
            let (Some(matrix), Some(owner)) = (world.get(owner), transforms.get(owner)) else {
                return EmitterTransform::IDENTITY;
            };
            let [px, py, pz] = owner.rest();
            let at = [px + lx, py + ly, pz + lz];
            let mut rows = matrix.rows;
            for row in &mut rows {
                let [rx, ry, rz, rw] = *row;
                *row = [rx, ry, rz, rx * at[0] + ry * at[1] + rz * at[2] + rw];
            }
            EmitterTransform { rows }
        };
        // A composite's emitter points follow the skeleton's, as the client's
        // combine appends them.
        let own = self.emitter_points.iter().map(|anchor| {
            let owner = usize::try_from(anchor.transform).unwrap_or(usize::MAX);
            place(owner, anchor.local)
        });
        points
            .iter()
            .zip(owners)
            .map(|(point, owner)| place(owner, point.position))
            .chain(own)
            .collect()
    }

    /// Each cloud's emitter frames and space at sequence time `tick` under
    /// `root`, where the client keeps them ([`super::super::clouds::CloudSlots`],
    /// [`CloudFrames`]): `slot_zero` is what world slot 0 holds before the
    /// bone loop writes it (the model's placement; a linked item's link
    /// point frame, unscaled). `None` without a skeleton, or for a composite
    /// (the combined skeleton's slots are not known), where the caller keeps
    /// the points.
    #[must_use]
    pub fn cloud_frames_at(
        &self,
        tick: i32,
        root: PoseMatrix,
        slot_zero: &[[f32; 4]; 3],
    ) -> Option<CloudFrames> {
        let skeleton = self.skeleton()?;
        let pose = Pose::at_tick_viewed(&skeleton, tick, root, None).ok()?;
        self.cloud_frames_of(&pose, slot_zero)
    }

    /// The clouds under a world-space `pose`: each emitter by
    /// [`super::super::clouds::framed_emitter`] (`R⁻¹ · P` in its cloud's space
    /// `world[draw]`). Slot 0 no bone writes (every transform ancestor-only,
    /// as the emitter-only auras and the drop sparkle) holds the root
    /// ([`super::super::clouds::world_slot`]). A later draw slot past the palette is
    /// one no bone writes: the cloud is in world space (assumed: the unwritten
    /// slot is the identity); a negative slot field restores that same slot, so
    /// its emitter sits on its point, a non-negative one restores slot 0 (the
    /// action points). A shape-2 cloud is put in world space, its emitters at
    /// `world[draw] · R⁻¹ · P` (its vertices are world).
    pub(in crate::agent_model) fn cloud_frames_of(
        &self,
        pose: &Pose,
        slot_zero: &[[f32; 4]; 3],
    ) -> Option<CloudFrames> {
        self.cloud_frames_with(pose, slot_zero, &self.action_points_of(pose))
    }

    /// [`Self::cloud_frames_of`] with `pose`'s action points already taken
    /// ([`Self::action_points_of`]; the emitter step shares them).
    pub(in crate::agent_model) fn cloud_frames_with(
        &self,
        pose: &Pose,
        slot_zero: &[[f32; 4]; 3],
        points: &[EmitterTransform],
    ) -> Option<CloudFrames> {
        if !matches!(self.lookup, Lookup::Compacted) {
            return None;
        }
        let skeleton = self.skeleton()?;
        let transforms = skeleton.transforms();
        let owners = owners_from_flags(
            transforms.iter().map(Transform::flags),
            skeleton.action_points().len(),
        )
        .ok()?;
        let written = super::super::clouds::slots_written_before(
            transforms.iter().map(Transform::is_ancestor_only),
        );
        let palette: Vec<[[f32; 4]; 3]> = pose.palette().iter().map(|m| m.rows).collect();
        let default_slot = self.cloud_default_slot();
        let mut frames = CloudFrames::default();
        for cloud in &self.clouds {
            let slots = cloud.slots(default_slot);
            let vertices = cloud.spawns_on_vertices();
            let emitters = cloud
                .frames()
                .iter()
                .map(|&at| {
                    let point = *points.get(at)?;
                    let reached = owners
                        .get(at)
                        .and_then(|&owner| written.get(owner))
                        .copied()
                        .unwrap_or(0);
                    Some(super::super::clouds::framed_emitter(
                        point, slots, reached, &palette, slot_zero, vertices,
                    ))
                })
                .collect();
            frames.emitters.push(emitters);
            let space = super::super::clouds::world_slot(slots.draw, &palette, slot_zero);
            frames.spaces.push(space.copied().filter(|_| !vertices));
        }
        Some(frames)
    }
}

/// Where the point of frame `at` stands.
fn point_of(frames: &[EmitterTransform], at: usize) -> Option<[f32; 3]> {
    let rows = frames.get(at)?.rows;
    Some([rows[0][3], rows[1][3], rows[2][3]])
}
