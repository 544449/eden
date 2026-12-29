//! The pregame birds' instances in a [`PropAnimation`]
//! (`crate::scene::birds` has the client's account).
//!
//! Each bird is an ordinary posed instance of the bird model: it plays
//! [`BIRD_SEQUENCE`] on its own clock, advanced by the frame's `dt` like every
//! scene model. What is particular to it is its root, which the rig's action
//! points move every frame: [`PropAnimation::step_birds`] runs at the top of
//! [`PropAnimation::update`] (the rig steps and places the birds before each bird's own
//! animation), and the rig's clock follows [`PropAnimation::prime`].

use eden_assets::model::PoseMatrix;

use super::PropAnimation;
use crate::scene::birds::{BIRD_SEQUENCE, BIRD_SEQUENCE_FLAGS, BirdFlock};

impl PropAnimation {
    /// One bird of `model_id` (already registered with
    /// [`PropAnimation::add_model`]): created at the origin, playing [`BIRD_SEQUENCE`],
    /// then stepped `phase_ticks` once. Returns the instance, or `None` when the model
    /// is not posed here.
    pub(crate) fn add_bird(
        &mut self,
        model_id: u32,
        prop_index: usize,
        phase_ticks: i32,
    ) -> Option<usize> {
        let &model = self.by_id.get(&model_id)?;
        let at = self.instances.len();
        let _ = self.add_instance(model, prop_index, (PoseMatrix::IDENTITY, [0.0; 3]));
        let _played = self.install(at, BIRD_SEQUENCE, BIRD_SEQUENCE_FLAGS);
        let held = self.models.get(model)?;
        let skeleton = held.skeleton.skeleton();
        let mut sounds = Vec::new();
        self.instances
            .get_mut(at)?
            .animate_time(&skeleton, phase_ticks, &mut sounds);
        Some(at)
    }

    /// Hands the flock its rig and places every bird at the rig's current
    /// pose.
    pub(crate) fn set_birds(&mut self, flock: BirdFlock) {
        self.birds = Some(flock);
        self.place_birds();
    }

    /// The flock, when this scene has one.
    #[must_use]
    pub fn birds(&self) -> Option<&BirdFlock> {
        self.birds.as_ref()
    }

    /// Instance `at`'s root (its position and scale).
    #[must_use]
    pub fn root(&self, at: usize) -> Option<PoseMatrix> {
        self.instances.get(at).map(|i| i.root)
    }

    /// The rig's half: the rig's clock by `ticks`, then every bird's root at
    /// its point. A no-op without a flock.
    pub(super) fn step_birds(&mut self, ticks: i32) {
        if let Some(flock) = self.birds.as_mut() {
            flock.advance(ticks);
        }
        self.place_birds();
    }

    /// Every bird's root at the rig's current pose; a bird whose root moved
    /// is posed again on the next [`PropAnimation::update`].
    pub(super) fn place_birds(&mut self) {
        let Some(flock) = self.birds.as_ref() else {
            return;
        };
        let placements = match flock.placements() {
            Ok(placements) => placements,
            Err(error) => {
                tracing::warn!(%error, "pregame birds: the rig will not place them");
                return;
            }
        };
        for (at, root) in placements {
            if let Some(instance) = self.instances.get_mut(at) {
                instance.root = root;
            }
        }
    }
}
