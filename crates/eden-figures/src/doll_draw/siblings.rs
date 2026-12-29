//! A model's parts drawn back to front among themselves: hair, a beard, a
//! hood's fur edge, a flag's shells.
//!
//! The client sorts every part of such a queue band by its own bound,
//! whatever shader draws it. Eden gives a model's parts the model's one box,
//! so their distances tie, and breaks the tie by that bound
//! ([`eden_render::SiblingBound`]).

use eden_client::CharacterGeometry;
use eden_client::agent_model::AgentModel;
use eden_client::agent_model::part_bound::RestBound;
use eden_client::props::animation::PaletteRows;
use eden_render::DrawBand;

/// A model's parts in the bands drawn back to front, each with its bound at
/// rest.
#[derive(Debug)]
pub struct Siblings(Vec<(usize, RestBound)>);

impl Siblings {
    /// `model`'s; `None` when fewer than two parts need an order.
    pub fn of(model: &AgentModel) -> Option<Self> {
        let bands = (0..model.len()).map(|i| model.part_state(i).map(|s| s.band));
        Self::new(bands, |i| RestBound::of(model, i))
    }

    /// As [`Self::of`], of the pregame character `geometry`.
    pub fn of_character(geometry: &CharacterGeometry) -> Option<Self> {
        let bands = (0..geometry.len()).map(|i| geometry.part_state(i).map(|s| s.band));
        Self::new(bands, |i| RestBound::of_character(geometry, i))
    }

    /// The sorted parts of `bands`, by part, each with its `rest` bound.
    fn new(
        bands: impl Iterator<Item = Option<u8>>,
        rest: impl Fn(usize) -> RestBound,
    ) -> Option<Self> {
        let parts = sorted_parts(bands);
        (parts.len() > 1).then(|| Self(parts.into_iter().map(|i| (i, rest(i))).collect()))
    }

    /// Whether part `i` is one of them.
    pub fn holds(&self, i: usize) -> bool {
        self.0.iter().any(|&(part, _)| part == i)
    }

    /// Keys each (scene part `part(i)`) by its bound under the frame's
    /// `palettes`, one per model part.
    pub fn key(
        &self,
        scene: &mut eden_render::Scene,
        part: &dyn Fn(usize) -> Option<eden_render::PartId>,
        palettes: &[Vec<PaletteRows>],
    ) {
        for (i, rest) in &self.0 {
            if let (Some(id), Some(palette)) = (part(*i), palettes.get(*i)) {
                let _live = scene.set_sibling_bound(id, rest.posed(palette));
            }
        }
    }
}

/// The parts whose queue band (`bands`, by part; `None` for a part without a
/// draw state) is drawn back to front.
fn sorted_parts(bands: impl Iterator<Item = Option<u8>>) -> Vec<usize> {
    bands
        .enumerate()
        .filter(|&(_, band)| {
            band.and_then(DrawBand::new)
                .is_some_and(DrawBand::sorted_by_distance)
        })
        .map(|(i, _)| i)
        .collect()
}

/// `model`'s box at rest round all its parts, at `scale`.
pub(super) fn model_box(model: &AgentModel, scale: f32) -> Option<([f32; 3], [f32; 3])> {
    (0..model.len())
        .filter_map(|i| model.part(i).map(|(_, _, _, min, max, ..)| (min, max)))
        .reduce(|(min, max), (lo, hi)| {
            (
                [min[0].min(lo[0]), min[1].min(lo[1]), min[2].min(lo[2])],
                [max[0].max(hi[0]), max[1].max(hi[1]), max[2].max(hi[2])],
            )
        })
        .map(|(min, max)| (min.map(|v| v * scale), max.map(|v| v * scale)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, reason = "test fixture")]
    use super::*;

    /// **A part is a sibling by its queue band alone**: bands 11 and 4 are
    /// drawn back to front, the opaque ones and 12 are not, nor is a part
    /// without a draw state. Fails on a test of the blend, or with every part
    /// taken.
    #[test]
    fn the_queue_band_alone_makes_a_sibling() {
        let bands = [Some(2), Some(11), None, Some(12), Some(4), Some(0)];
        assert_eq!(sorted_parts(bands.into_iter()), vec![1, 4]);
    }

    /// Real archive: **a beard goes before the fur edge of the hood over
    /// it**, seen from the front. The hood's edge has no fixed-function
    /// blend (its shader's pass has), and its box's centre lies BEHIND the
    /// beard's: only their nearest points give the order. Fails with siblings
    /// picked by the blend (one is left, so no order), or a key from the
    /// centre.
    #[test]
    #[ignore = "reads EDEN_GAME_DAT"]
    fn a_beard_goes_before_the_hood_over_it() {
        use eden_client::agent_model::{AgentKind, Placement, synthetic::demo_scene};
        let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
            assert!(
                std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
                "EDEN_REQUIRE_GAME_DAT is set but EDEN_GAME_DAT is not"
            );
            return;
        };
        let loader =
            eden_client::PregameLoader::open_container_then_legacy(None, Some(dat.as_ref()))
                .expect("the archive opens");
        // A bearded face under a hood with a fur edge.
        let mut kind = demo_scene::demo_kinds().swap_remove(0);
        let AgentKind::Player { appearance, worn } = &mut kind else {
            panic!("the demo's first is the player");
        };
        *appearance = 0x011b_1406;
        worn.truncate(1);
        worn[0].item_id = 1912;
        let model = loader.agent_model(&kind.into()).expect("the player loads");
        let siblings = Siblings::of(&model).expect("two parts need an order");
        let [(beard, beard_rest), (edge, edge_rest)] = siblings.0.as_slice() else {
            panic!("the beard and the hood's edge: {siblings:?}");
        };
        let blend = |i: usize| {
            eden_mapdraw::part_draw::part_blend(model.part_state(i).expect("a draw state"))
        };
        assert!(blend(*beard).is_some() && blend(*edge).is_none());
        let placement = Placement {
            position: [0.0; 3],
            facing: [0.0, 1.0],
            scale: 1.0,
        };
        let palettes = model.palettes_at_root(None, placement.root());
        let bound = |i: usize, rest: &RestBound| rest.posed(&palettes[i]).expect("a bound");
        let (beard, edge) = (bound(*beard, beard_rest), bound(*edge, edge_rest));
        // The eye stands on +y.
        assert!(beard.0[1] > edge.0[1], "centres {beard:?} {edge:?}");
        assert!(beard.0[1] + beard.1 < edge.0[1] + edge.1, "nearest points");
    }
}
