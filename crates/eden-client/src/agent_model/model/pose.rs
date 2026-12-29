//! Posing a model: its parts' palettes, bone matrices, world box and placement.

use eden_assets::model::billboard::ViewBases;
use eden_assets::model::{
    Pose, PoseMatrix, Skeleton, group_palette, group_palette_rows, uncompacted_lookup,
};

use super::super::Placement;
use super::super::sequences::AgentAnimator;
use super::{AgentModel, AgentPose, Lookup};
use crate::props::animation::{Bounds, PaletteRows};

/// How far past its rest box a posed agent may reach, as a fraction of the
/// box's largest extent. A culling margin of Eden's: an attack swing leaves the
/// rest box, and a part culled while on screen is the worse error.
const POSE_MARGIN: f32 = 0.5;

impl AgentModel {
    /// Skeleton bone `id`'s world matrix under `animator` and `placement`
    /// (a cloth obstacle's model transform): each of `ids` that
    /// resolves.
    #[must_use]
    pub fn bone_matrices(
        &self,
        animator: &AgentAnimator,
        placement: &Placement,
        ids: &[u32],
    ) -> Vec<(u32, crate::props::animation::PaletteRows)> {
        let Some(posed) = self.skeleton_for(animator.sequence()) else {
            return Vec::new();
        };
        let tick = animator.tick().unwrap_or(i32::MIN);
        self.bone_matrices_on(&posed, tick, placement.root(), ids)
    }

    /// [`AgentModel::bone_matrices`] at sequence time `tick` under the
    /// placement matrix `root` (a map prop's).
    #[must_use]
    pub fn bone_matrices_at(
        &self,
        tick: i32,
        root: PoseMatrix,
        ids: &[u32],
    ) -> Vec<(u32, crate::props::animation::PaletteRows)> {
        let Some(skeleton) = self.skeleton() else {
            return Vec::new();
        };
        self.bone_matrices_on(&skeleton, tick, root, ids)
    }

    /// [`AgentModel::bone_matrices_at`] posed by skeleton sequence
    /// `sequence` (on the skeleton its keys live on, as
    /// [`Self::palettes_on_sequence`]): a pregame idle's cloth obstacles.
    #[must_use]
    pub fn bone_matrices_on_sequence(
        &self,
        sequence: u32,
        tick: i32,
        root: PoseMatrix,
        ids: &[u32],
    ) -> Vec<(u32, crate::props::animation::PaletteRows)> {
        let Some(posed) = self.skeleton_for(Some(sequence)) else {
            return Vec::new();
        };
        self.bone_matrices_on(&posed, tick, root, ids)
    }

    /// [`AgentModel::bone_matrices_at`] on `skeleton`.
    fn bone_matrices_on(
        &self,
        skeleton: &Skeleton<'_>,
        tick: i32,
        root: PoseMatrix,
        ids: &[u32],
    ) -> Vec<(u32, crate::props::animation::PaletteRows)> {
        let Ok(pose) = Pose::at_tick_viewed(skeleton, tick, root, None) else {
            return Vec::new();
        };
        self.bone_matrices_of(&pose, ids)
    }

    /// [`Self::bone_matrices_on`] under a pose already composed.
    pub(in crate::agent_model) fn bone_matrices_of(
        &self,
        pose: &Pose,
        ids: &[u32],
    ) -> Vec<(u32, crate::props::animation::PaletteRows)> {
        let mut world = uncompacted_lookup(pose);
        ids.iter()
            .filter_map(|&id| {
                let m = match self.lookup {
                    Lookup::Compacted => pose.matrix(eden_assets::model::TransformId(id)),
                    Lookup::Uncompacted => world(eden_assets::model::TransformId(id)),
                }?;
                Some((id, m.rows))
            })
            .collect()
    }

    /// The pose at `animator`'s tick (the rest pose without one) under
    /// `placement`: every part's palette in world space.
    ///
    /// **The box is conservative, not exact**: the rest box's eight corners
    /// under the placement, grown by half its largest extent.
    /// Exact per-group boxes are `props::animation`'s and private to it.
    ///
    /// A model with no rig, or whose pose or palette will not compose, is
    /// drawn **rigid**: one matrix per part, the placement. `mesh.vert` clamps
    /// every vertex to the last group, so one matrix places any geoset.
    ///
    /// During a cross-fade ([`AgentAnimator::blend`]) every node blends the
    /// outgoing clip in (`super::super::blend`).
    #[must_use]
    pub fn pose(&self, animator: &AgentAnimator, placement: &Placement) -> AgentPose {
        self.pose_viewed(animator, placement, None)
    }

    /// [`Self::pose`] with the billboard transforms (bit 30/31) turned to
    /// `view`, as a prop's are (the geometry animate builds
    /// them in world space for every instance).
    #[must_use]
    pub fn pose_viewed(
        &self,
        animator: &AgentAnimator,
        placement: &Placement,
        view: Option<&ViewBases>,
    ) -> AgentPose {
        let root = placement.root();
        let palettes = self
            .skinned_blended(animator, root, view)
            .unwrap_or_else(|| self.rigid(root));
        AgentPose {
            palettes,
            bounds: self.world_bounds(placement),
        }
    }

    /// [`Self::pose_viewed`] from a world-space `pose` already composed.
    pub(in crate::agent_model) fn pose_of(&self, pose: &Pose, placement: &Placement) -> AgentPose {
        let root = placement.root();
        let palettes = self.palettes(pose).unwrap_or_else(|| self.rigid(root));
        AgentPose {
            palettes,
            bounds: self.world_bounds(placement),
        }
    }

    /// [`Self::pose`] at `tick` (the rest pose for `None`): for a model played
    /// by its own clock rather than an agent's state, such as a ghost
    /// (`agent_model::ghost`).
    #[must_use]
    pub fn pose_at_tick(&self, tick: Option<i32>, placement: &Placement) -> AgentPose {
        let root = placement.root();
        let palettes = self
            .skinned(tick, root, None)
            .unwrap_or_else(|| self.rigid(root));
        AgentPose {
            palettes,
            bounds: self.world_bounds(placement),
        }
    }

    /// One palette per part at `tick` under the placement matrix `root` (a
    /// map prop's), rigid where the rig will not pose.
    #[must_use]
    pub fn palettes_at_root(&self, tick: Option<i32>, root: PoseMatrix) -> Vec<Vec<PaletteRows>> {
        self.skinned(tick, root, None)
            .unwrap_or_else(|| self.rigid(root))
    }

    /// One palette per part with skeleton sequence `sequence` playing at
    /// `tick` under `root`: posed on the skeleton that sequence's keys live
    /// in ([`Self::skeleton_for`], an additional animation file's when it
    /// names one). `None` when the rig will not pose.
    #[must_use]
    pub fn palettes_on_sequence(
        &self,
        sequence: u32,
        tick: i32,
        root: PoseMatrix,
    ) -> Option<Vec<Vec<PaletteRows>>> {
        let skeleton = self.skeleton_for(Some(sequence))?;
        self.skinned_on(&skeleton, Some(tick), root, None)
    }

    /// [`Self::palettes_at_root`] with its billboards facing `view`
    /// (the model's view change reaches every instance model, a ghost's too).
    #[must_use]
    pub fn palettes_at_root_viewed(
        &self,
        tick: Option<i32>,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Vec<Vec<PaletteRows>> {
        self.skinned(tick, root, view)
            .unwrap_or_else(|| self.rigid(root))
    }

    /// Whether [`Self::pose`] would skin this model at `animator`'s tick.
    #[must_use]
    pub fn poses_skinned(&self, animator: &AgentAnimator) -> bool {
        self.skeleton_for(animator.sequence())
            .and_then(|s| self.skinned_on(&s, animator.tick(), PoseMatrix::IDENTITY, None))
            .is_some()
    }

    /// [`Self::skinned`] under `animator`: the current clip on its skeleton
    /// ([`Self::skeleton_for`]), the outgoing clip's `(tick, weight)` blended
    /// in on its own: the model-space blend, then `root` on the left of every
    /// matrix.
    fn skinned_blended(
        &self,
        animator: &AgentAnimator,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Option<Vec<Vec<PaletteRows>>> {
        if !animator.deformers().is_empty() {
            return self.skinned_deformed(animator, root, view);
        }
        let skeleton = self.skeleton_for(animator.sequence())?;
        let (Some(tick), Some((old, w))) = (animator.tick(), animator.blend()) else {
            return self.skinned_on(&skeleton, animator.tick(), root, view);
        };
        let outgoing = self.skeleton_for(animator.outgoing_sequence())?;
        let clips = super::super::blend::Clips {
            current: (&skeleton, tick),
            outgoing: (&outgoing, old),
            weight: w,
        };
        if let Some(view) = view {
            // The root is inside a viewed pose: its billboards face the
            // world camera.
            let pose = super::super::blend::blended_pose_viewed(&clips, root, view).ok()?;
            return self.palettes(&pose);
        }
        let pose = super::super::blend::blended_pose(&clips).ok()?;
        // `Mul` is the 3x4 compose (`PoseMatrix`'s docs), not integer
        // arithmetic.
        #[allow(clippy::arithmetic_side_effects)]
        let placed = |m: PoseMatrix| root * m;
        let mut palettes = Vec::with_capacity(self.groups.len());
        for groups in &self.groups {
            let palette = match self.lookup {
                Lookup::Compacted => {
                    group_palette_rows(groups, |id| pose.matrix(id).map(placed)).ok()?
                }
                Lookup::Uncompacted => {
                    let mut world = uncompacted_lookup(&pose);
                    group_palette_rows(groups, |id| world(id).map(placed)).ok()?
                }
            };
            palettes.push(palette);
        }
        Some(palettes)
    }

    fn skinned(
        &self,
        tick: Option<i32>,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Option<Vec<Vec<PaletteRows>>> {
        let skeleton = self.skeleton()?;
        self.skinned_on(&skeleton, tick, root, view)
    }

    /// [`Self::skinned`] on `skeleton` (the model's own or an additional
    /// file's, [`Self::skeleton_for`]).
    fn skinned_on(
        &self,
        skeleton: &Skeleton<'_>,
        tick: Option<i32>,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Option<Vec<Vec<PaletteRows>>> {
        let tick = tick.unwrap_or(i32::MIN);
        let pose = Pose::at_tick_viewed(skeleton, tick, root, view).ok()?;
        self.palettes(&pose)
    }

    /// [`Self::skinned_blended`] with the deformers' transforms
    /// posed by the geometry animate's deformer branch (`super::super::deformer`): the
    /// normal pass (the cross-fade or the current clip), then each deformed
    /// transform the double animate `(current, deformer, weight)`.
    fn skinned_deformed(
        &self,
        animator: &AgentAnimator,
        root: PoseMatrix,
        view: Option<&ViewBases>,
    ) -> Option<Vec<Vec<PaletteRows>>> {
        let skeleton = self.skeleton_for(animator.sequence())?;
        let tick = animator.tick().unwrap_or(i32::MIN);
        let outgoing = animator
            .blend()
            .and_then(|b| Some((self.skeleton_for(animator.outgoing_sequence())?, b)));
        let mut samples = match &outgoing {
            Some((old_skeleton, (old, w))) => {
                super::super::blend::blended_samples(&super::super::blend::Clips {
                    current: (&skeleton, tick),
                    outgoing: (old_skeleton, *old),
                    weight: *w,
                })
            }
            None => skeleton
                .transforms()
                .iter()
                .map(|t| eden_assets::model::LocalSample::at_tick(t, tick))
                .collect(),
        };
        animator
            .deformers()
            .apply(&mut samples, &skeleton, tick, |s| {
                self.skeleton_for(Some(s))
            });
        let pose = Pose::from_samples_viewed(&skeleton, &samples, root, view).ok()?;
        self.palettes(&pose)
    }

    /// One rigid matrix per part, the placement: what draws where the rig
    /// will not pose.
    fn rigid(&self, root: PoseMatrix) -> Vec<Vec<PaletteRows>> {
        vec![vec![root.rows]; self.parts.len()]
    }

    /// One palette per part out of a world-space `pose`.
    pub(super) fn palettes(&self, pose: &Pose) -> Option<Vec<Vec<PaletteRows>>> {
        let mut palettes = Vec::with_capacity(self.groups.len());
        for groups in &self.groups {
            let palette = match self.lookup {
                Lookup::Compacted => group_palette(groups, pose)
                    .ok()?
                    .into_iter()
                    .map(|m| m.rows)
                    .collect(),
                Lookup::Uncompacted => group_palette_rows(groups, uncompacted_lookup(pose)).ok()?,
            };
            palettes.push(palette);
        }
        Some(palettes)
    }

    /// The rest box under `placement`, grown by half its largest extent.
    #[must_use]
    pub fn world_bounds(&self, placement: &Placement) -> Bounds {
        self.world_bounds_at(placement.root())
    }

    /// [`Self::world_bounds`] under the placement matrix `root`.
    #[must_use]
    pub fn world_bounds_at(&self, root: PoseMatrix) -> Bounds {
        let [r0, r1, r2] = root.rows;
        let position = [r0[3], r1[3], r2[3]];
        let origin = (position, position);
        let Some((lo, hi)) = self.local else {
            return origin;
        };
        let [lx, ly, lz] = lo;
        let [hx, hy, hz] = hi;
        let mut out: Option<Bounds> = None;
        for x in [lx, hx] {
            for y in [ly, hy] {
                for z in [lz, hz] {
                    let p = root.transform_point([x, y, z]);
                    out = Some(match out {
                        None => (p, p),
                        Some((min, max)) => (
                            [min[0].min(p[0]), min[1].min(p[1]), min[2].min(p[2])],
                            [max[0].max(p[0]), max[1].max(p[1]), max[2].max(p[2])],
                        ),
                    });
                }
            }
        }
        let (min, max) = out.unwrap_or(origin);
        let extent = (max[0] - min[0]).max(max[1] - min[1]).max(max[2] - min[2]);
        let grow = extent * POSE_MARGIN;
        (min.map(|v| v - grow), max.map(|v| v + grow))
    }
}

impl Placement {
    /// Model to world: `position + scale * R v`, with `R`'s columns
    /// `(f x up, f, up)` for the facing `f` and model up `+z` (the game's world up is
    /// `-Z`, so `+z` in the model is down and stays down).
    ///
    /// Assumed: **the model's forward is `+y`.** The agent's basis is `u = facing`, `v =
    /// (0,0,-1)`. `+y` is the pregame doll's: its placements face `+y` and it is drawn with the
    /// identity (`scene::placement`), and a map prop at rest is the identity with `b = +y`
    /// (`map_content::geometry::prop_rotation`).
    #[must_use]
    pub fn root(&self) -> PoseMatrix {
        let [fx, fy] = self.facing_unit();
        let s = self.scale;
        // Columns: x' = (fy, -fx, 0), y' = (fx, fy, 0), z' = (0, 0, 1).
        let p = self.position;
        PoseMatrix {
            rows: [
                [s * fy, s * fx, 0.0, p[0]],
                [-s * fx, s * fy, 0.0, p[1]],
                [0.0, 0.0, s, p[2]],
            ],
        }
    }

    /// The facing normalised; `+y` for a zero or non-finite one.
    #[must_use]
    pub fn facing_unit(&self) -> [f32; 2] {
        let [x, y] = self.facing;
        let len = x.hypot(y);
        if len.is_finite() && len > 0.0 {
            [x / len, y / len]
        } else {
            [0.0, 1.0]
        }
    }
}
