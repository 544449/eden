//! The fires the characters carry, for the lights of the night
//! (`crate::day_lights`): those of a character's own model and of the items
//! linked to it. A spell's effect and a projectile are ghosts, not its own:
//! their sparks give one light together, if no mesh of theirs gives any.
//! Meshes that glow are [`super::glows`]'.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT):
//! `RefreshAgents`, whose models carry their light.

use super::{GHOST_ID_BASE, LINK_ID_BASE, Live, particles_on};
use crate::day_lights::{CarriedFlame, CloudFlame, DayLights, Shown, sparks_of};
use eden_client::agent_model::AgentModel;
use eden_client::day_night::lights::Sparks;

/// Shows `lights` what burns and glows on the characters of `content` and in
/// their spells, the last of the frame, and has its lights made.
pub(super) fn finish_lights(
    lights: &mut DayLights,
    scene: &eden_render::Scene,
    content: &crate::map_load::content::MapContent,
) {
    let mut player = None;
    if let (Some(shown), Some(inner)) = (lights.shown(), content.agents.inner.as_ref()) {
        let mut live = inner.live.borrow_mut();
        live.show_fires(shown, content.lighting.mod2x);
        live.show_sparks(shown, content.lighting.mod2x);
        live.show_glows(scene, shown);
        player = live.player_point();
    }
    lights.finish(player);
}

/// Whether the drawn agent `id` is a character, a gadget or an item, or linked
/// to one: no ghost.
pub(super) const fn is_own(id: u32) -> bool {
    id < GHOST_ID_BASE || id >= LINK_ID_BASE
}

/// A number for cloud or part `index` of agent `id`, the same while it burns.
pub(super) fn key(id: u32, index: usize) -> u64 {
    (u64::from(id) << 32) | u64::from(u32::try_from(index).unwrap_or(u32::MAX))
}

/// Each particle cloud of an effect's `model` that gives light; none if its
/// meshes do ([`super::glows`]): the effects with both are bright by those, and
/// their sparks would only take the lamps' places. `mod2x`: the map's.
pub(super) fn sparks_that_light(model: &AgentModel, mod2x: bool) -> Vec<Option<CloudFlame>> {
    if super::glows::effect_glows(model, mod2x) {
        return Vec::new();
    }
    sparks_of(model, mod2x)
}

impl Live {
    /// Shows `lights` the fires among the clouds [`Live::feed_particles`]
    /// draws.
    fn show_fires(&mut self, lights: &mut Shown, mod2x: bool) {
        if !particles_on() {
            return;
        }
        for (id, index) in self.world.agents().filter(|&(id, _)| is_own(id)) {
            let Some(model) = self.world.model(index) else {
                continue;
            };
            let flames = self
                .fires
                .entry(index)
                .or_insert_with(|| CarriedFlame::all_of(model, mod2x));
            if flames.iter().all(Option::is_none) {
                continue;
            }
            let gadget = self.gadgets.iter().any(|&(gadget, _)| gadget == id);
            for draw in self.world.cloud_draws(id) {
                if let Some(Some(flame)) = flames.get(draw.cloud) {
                    lights.see_carried(flame, &draw, (key(id, draw.cloud), gadget));
                }
            }
        }
    }

    /// Shows `lights` the sparks of the effects among the clouds
    /// [`Live::feed_particles`] draws.
    fn show_sparks(&mut self, lights: &mut Shown, mod2x: bool) {
        if !particles_on() {
            return;
        }
        for (id, index) in self.world.agents().filter(|&(id, _)| !is_own(id)) {
            let Some(model) = self.world.model(index) else {
                continue;
            };
            let clouds = self
                .sparks
                .entry(index)
                .or_insert_with(|| sparks_that_light(model, mod2x));
            if clouds.iter().all(Option::is_none) {
                continue;
            }
            let mut sparks = Sparks::default();
            for draw in self.world.cloud_draws(id) {
                if let Some(Some(cloud)) = clouds.get(draw.cloud) {
                    cloud.add_to(&mut sparks, &draw);
                }
            }
            lights.see_sparks(u64::from(id), sparks);
        }
    }

    /// Where the player's character is drawn; `None` without one, or while
    /// the view is away from it.
    fn player_point(&self) -> Option<[f32; 3]> {
        let player = self.player_id().filter(|_| !self.detached)?;
        self.world.placement(player).map(|(p, _)| p.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails when every id counts as its own.
    #[test]
    fn a_ghost_carries_no_fire() {
        assert!(is_own(1) && is_own(LINK_ID_BASE) && is_own(u32::MAX));
        assert!(!is_own(GHOST_ID_BASE) && !is_own(LINK_ID_BASE - 1));
        assert_ne!(key(1, 0), key(1, 1));
        assert_ne!(key(1, 0), key(2, 0));
    }

    /// What the sparks of the effect in `file` make, a second after it began,
    /// drawn 400 before the eye: its lights, each with its height.
    fn lights_of(source: &eden_store::LegacyArchiveSource, file: u32) -> Vec<f32> {
        use eden_client::agent_model::AgentKind;
        use eden_client::agent_model::clouds::{CloudSims, VisFrame};
        const REST: [[f32; 4]; 3] = [
            [1.0, 0.0, 0.0, 400.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let kind = AgentKind::Npc {
            model_file_id: file,
        };
        let model = AgentModel::load(source, &kind).expect("an effect");
        let root = eden_assets::model::PoseMatrix { rows: REST };
        let clouds = model.clouds();
        let tracks = model.vis_tracks();
        let mut sims = CloudSims::new(clouds, 7);
        for tick in (model.rest_vis_tick()..).step_by(3_333).take(30) {
            let frames = model
                .cloud_frames_at(tick, root, &root.rows)
                .expect("frames");
            let vis = tracks.as_ref().map(|tracks| VisFrame {
                tracks,
                lists: model.cloud_vis(),
                tick,
            });
            sims.advance_framed(clouds, vis, (0.033, None), &frames);
        }
        let looks = sparks_that_light(&model, true);
        let mut sparks = Sparks::default();
        for draw in sims.draws(clouds) {
            if let Some(Some(cloud)) = looks.get(draw.cloud) {
                cloud.add_to(&mut sparks, &draw);
            }
        }
        let lights =
            crate::day_lights::lit_at_night(|shown| shown.see_sparks(u64::from(file), sparks));
        lights.iter().map(|light| -light.position[2]).collect()
    }

    /// **A FIREWORK'S BURST IS ONE LIGHT**, up where it bursts. The sparks of
    /// an effect whose meshes shine give none, and no spark that covers, as a
    /// party popper's do and as blood does.
    ///
    /// Fails when `effect_glows` is always false, or sparks that cover are seen
    /// as well (`adds`).
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
    fn only_bursts_that_add_and_have_no_glowing_mesh_give_light() {
        const LOW_FIREWORK: u32 = 174_539;
        const PARTY_POPPER: u32 = 281_653;
        const SUGAR_JOLT: u32 = 49_556;
        let Some(path) = eden_core::retail::game_dat_path() else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
            return;
        };
        let source = eden_store::LegacyArchiveSource::open(&path).expect("the archive opens");
        let burst = lights_of(&source, LOW_FIREWORK);
        let [up] = burst.as_slice() else {
            panic!("one light: {burst:?}");
        };
        assert!((300.0..600.0).contains(up), "{up}");
        assert_eq!(lights_of(&source, PARTY_POPPER), []);
        assert_eq!(lights_of(&source, SUGAR_JOLT), []);
    }
}
