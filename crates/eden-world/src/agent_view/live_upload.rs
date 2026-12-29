//! The drawn agents' GPU side: the dx9s texture transforms and particles fed to the scene, the dx9s pipeline, and a model's upload.

use super::effects::model_effects;
use super::{
    AgentLoader, Live, SOLID_TEXTURE_SIDE, WARMED_EFFECTS, agent_blit, agent_part,
    apply_part_programs, apply_part_state, effect_key, particles_on, siblings::Siblings,
    streak_batch, warm_part_effects,
};
use eden_figures::doll_draw::agent_particle_batches;

use eden_figures::doll_draw::feed_translated;

impl Live {
    /// Every drawn agent's translated (`DX9S`) parts get this frame's
    /// constants ([`feed_translated`]).
    pub(super) fn feed_dx9s(&mut self, scene: &mut eden_render::Scene) {
        let global = eden_client::part_stages::model_clock_ticks(self.model_clock);
        for (id, index) in self.world.agents() {
            let Some(model) = self.world.model(index) else {
                continue;
            };
            let tick = self
                .world
                .pose_tick(id)
                .unwrap_or(eden_client::part_stages::NO_SEQUENCE_TICK);
            for (i, (_, part)) in self.layer.parts_of(id).into_iter().enumerate() {
                // Animated material constants (the shader constant
                // animation): the instance's passes re-prepared at this
                // frame's values (a hovered agent keeps its effect's).
                if model.part_constants_animate(i)
                    && !self.effects_drawn.contains_key(&id)
                    && let Some(dx9s) = self.dx9s.as_mut()
                {
                    let atlases = &self.composited;
                    let painted = &self.painted;
                    let blit = |slot: u8| agent_blit(painted, atlases, (id, index), slot);
                    dx9s.apply_agent(
                        scene,
                        part,
                        (model, i),
                        (&self.uploaded, &self.uploaded_cubes, &blit),
                        (global, tick),
                    );
                }
                feed_translated(scene, (model, i, part), (global, tick));
            }
        }
    }

    /// Every drawn agent's particle sprites and lightning ribbons this frame
    /// (`eden_client::agent_model::{clouds, lightning}`), each through its
    /// material's stage program (`eden_render::scene::particles`);
    /// `EDEN_PARTICLES=0` draws none.
    pub(super) fn feed_particles(&self, scene: &mut eden_render::Scene) {
        let mut batches = Vec::new();
        if let Some(stages) = self.stages.as_ref() {
            let eye = self.camera_view.map(|camera| camera.eye);
            let report = self.debug_cast.is_some();
            batches = agent_particle_batches(&self.world, (stages, &self.uploaded), eye, report);
        }
        if let Some(stages) = self.stages.as_ref().filter(|_| particles_on()) {
            for (_, streak) in &self.streaks {
                let texture = self
                    .streak_textures
                    .get(&streak.class_index())
                    .copied()
                    .flatten();
                if let Some(batch) = streak_batch(stages, streak, texture) {
                    batches.push(batch);
                }
            }
        }
        // Before the marks below, which are not in the world's light.
        super::dim_sprites(&mut batches, self.dim);
        let ribbon = self.stages.as_ref();
        if let Some(stages) = ribbon {
            let overlays = super::overlays::overlay_batches(
                (&self.quest_ribbon, self.quest_ribbon_occludes),
                &self.ground_rings,
            );
            for (triangles, occludes) in overlays {
                batches.extend(super::overlays::batch(stages, triangles, occludes));
            }
            // The Effect viewer's area ring, floor discs and attach markers,
            // depth tested as the ground rings.
            batches.extend(super::overlays::batch(stages, self.viewer.overlay(), true));
        }
        // The beams, then the rings once their sprite is up.
        if let Some(stages) = ribbon {
            batches.extend(super::overlays::beam_batch(stages, &self.loot_beams));
            if let Some(Some(atlas)) = self.loot_ring_texture {
                batches.extend(super::overlays::ring_batch(stages, &self.loot_rings, atlas));
            }
        }
        scene.set_particles(batches);
    }

    /// Makes the agent parts' `DX9S` mapper under the scene's rig, once.
    pub(super) fn ensure_dx9s(
        &mut self,
        scene: &eden_render::Scene,
    ) -> Result<(), eden_render::RenderError> {
        if self.dx9s.is_none() {
            self.dx9s = scene.dx9s_rig()?.map(|rig| {
                eden_mapdraw::dx9s_map::scene::Dx9sMapper::new(&rig)
                    .halving(self.halves_shader_light)
            });
        }
        Ok(())
    }

    /// Uploads model `index`'s textures and parts, and applies each part's
    /// draw state and stage program to its template (instances copy them).
    ///
    /// A `ghost`'s parts cast no sun shadow, as no ghost does in the client.
    /// (9097's `ONE/ZERO` blend already keeps it out of Eden's caster set; the
    /// switch is the rule for any ghost material.) Nor does one receive it, by
    /// its material: the marker's stages never read `DIFFUSE`, which is where
    /// Eden's sun shadow rides (`eden_client::pick`'s container test holds that
    /// for 9097).
    ///
    /// A `ghost`'s part whose own program cannot draw is hidden
    /// ([`Live::undrawn`]): the heat haze of 16 effects. Its layer names the
    /// scene copy, which the client binds for map props alone; on an effect
    /// it reads the layer's own texture, a small grey ramp, at the place on
    /// the screen. Those would be solid white drops over the fire.
    ///
    /// The model's hover and damage-flash techniques are asked for here too
    /// ([`warm_part_effects`]), so the first hover finds their pipelines built.
    pub(super) fn upload_model(
        &mut self,
        scene: &mut eden_render::Scene,
        loader: &AgentLoader,
        index: usize,
        (mod2x, ghost): (bool, bool),
    ) -> Result<(), eden_render::RenderError> {
        self.ensure_dx9s(scene)?;
        let effects = self.effects.get_or_init(|| model_effects(loader)).clone();
        for key in effects.iter().flat_map(|_| WARMED_EFFECTS) {
            let solid = effects
                .as_ref()
                .map_or_else(Vec::new, |e| e.solid_textures(effect_key(&key)));
            for (texture, texels) in solid {
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    self.uploaded.entry(texture)
                {
                    slot.insert(scene.queue_atlas(
                        SOLID_TEXTURE_SIDE,
                        SOLID_TEXTURE_SIDE,
                        &texels,
                    )?);
                }
            }
        }
        let Some(model) = self.world.model(index) else {
            return Ok(());
        };
        for texture in model.textures() {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                self.uploaded.entry(texture.file_id())
            {
                // One submission for all of them at the next frame's start,
                // not a submit and a wait each (`Scene::queue_atlas`): the
                // textures were the frame thread's cost of a new model.
                // Noted as a model's: a Texture quality change replaces it
                // in place (`crate::mod_swap`).
                slot.insert(eden_mapdraw::scene_texture::queue_model(scene, texture)?);
            }
        }
        // Kept past its upload: a new device takes it again.
        if let Some(cube) = self.env_cube.as_ref()
            && !self.uploaded_cubes.contains_key(&cube.file_id)
            && let Some(id) = scene.upload_dx9s_cube(cube.width, cube.height, &cube.faces)?
        {
            self.uploaded_cubes.insert(cube.file_id, id);
        }
        for cube in model.cubes() {
            if !self.uploaded_cubes.contains_key(&cube.file_id)
                && let Some(id) = scene.upload_dx9s_cube(cube.width, cube.height, &cube.faces)?
            {
                self.uploaded_cubes.insert(cube.file_id, id);
            }
        }
        for atlas in model.atlases() {
            // Raw alpha: a composited part's `DX9S` pass biases it itself.
            let id = scene.queue_atlas(atlas.width(), atlas.height(), atlas.pixels())?;
            self.composited.insert((index, atlas.slot()), id);
        }
        let mut parts = Vec::with_capacity(model.len());
        let mut composited = Vec::with_capacity(model.len());
        let blit = |slot: usize| self.composited.get(&(index, slot)).copied();
        for i in 0..model.len() {
            let Some((part, blitted)) = agent_part(model, i, &blit, &self.uploaded) else {
                continue;
            };
            composited.push(blitted);
            parts.push(part);
        }
        let ids = self
            .layer
            .add_model(scene, (eden_render::Subject::Agents, index), parts)?
            .to_vec();
        self.composited_parts.insert(index, composited.clone());
        let stages = self
            .stages
            .get_or_insert_with(|| eden_mapdraw::stage_map::StageMapper::new(scene, mod2x));
        if let Some(siblings) = Siblings::of(model) {
            self.siblings.insert(index, siblings);
        }
        for (i, id) in ids.into_iter().enumerate() {
            apply_part_state(scene, id, model, i);
            // Agents are lit in the characters' light zone.
            // The skinned mod2x (whole submodel, not per layer):
            // on a mod2x map a submodel the client leaves at x1 (no 0x22 layer,
            // so no rewrite) is doubled too.
            let staged_x2 = model
                .part_stages(i, mod2x)
                .and_then(Result::ok)
                .is_some_and(|stages| stages.tfactor_halved);
            scene.set_character_light(id, true, mod2x && !staged_x2);
            if ghost {
                scene.set_casts_shadow(id, false);
            }
            let drawn = apply_part_programs(
                (&mut *stages, self.dx9s.as_mut()),
                scene,
                (model, index, i, id),
                composited.get(i) == Some(&true),
                (&self.uploaded, &self.uploaded_cubes, &self.composited),
            );
            if ghost && !drawn {
                self.undrawn.insert((index, i));
                scene.set_hidden(id, true);
            }
            if let (Some(effects), Some(dx9s)) = (effects.as_deref(), self.dx9s.as_mut()) {
                warm_part_effects(
                    (dx9s, &mut self.effect_passes),
                    (loader, effects),
                    scene,
                    (model, index, i, id),
                    (&self.uploaded, &self.uploaded_cubes, &self.composited),
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_model::{AgentKind, AgentModel};

    use super::super::{DollUploads, load_doll_model_parts};
    use super::feed_translated;

    /// **AN EFFECT'S GLOW FADES AS ITS COLOUR RAMP SAYS**: the first ring of
    /// an aura of signs is drawn by a shader program that scales by the ramp's
    /// alpha, which goes from nothing to the whole and back. The second names
    /// no ramp and keeps its colour.
    ///
    /// Fails when the colour is not fed, or is fed halved.
    #[test]
    fn an_effects_ramp_reaches_its_translated_passes() {
        const RINGS: u32 = 299_447;
        const OTHER: [f32; 4] = [0.5; 4];
        let Some(path) = eden_core::retail::game_dat_path() else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
            return;
        };
        let source = eden_store::LegacyArchiveSource::open(&path).expect("the archive opens");
        let kind = AgentKind::Npc {
            model_file_id: RINGS,
        };
        let model = AgentModel::load(&source, &kind).expect("the aura");
        let Some(mut map) = eden_mapdraw::gpu_test::small_map("an effect's colour ramp") else {
            return;
        };
        let scene = map.scene();
        let mut uploads = DollUploads::new(scene);
        let ids = load_doll_model_parts(scene, &mut uploads, &model, 1.0).expect("it loads");
        let &[Some(first), Some(second)] = ids.as_slice() else {
            panic!("two rings: {ids:?}");
        };
        for part in [first, second] {
            assert!(scene.set_dx9s_model_colour(part, OTHER), "a program");
        }
        let mut alphas = std::collections::BTreeSet::new();
        for tick in (0..200_000).step_by(5_000) {
            feed_translated(scene, (&model, 0, first), (0, tick));
            feed_translated(scene, (&model, 1, second), (0, tick));
            let rgba = model.part_colour(0, 0, tick).expect("a ramp");
            let held = rgba.map(|c| f32::from(c) / 255.0);
            assert!(!scene.set_dx9s_model_colour(first, held), "{tick}");
            alphas.insert(rgba[3]);
        }
        assert_eq!((alphas.first(), alphas.last()), (Some(&0), Some(&255)));
        assert!(!scene.set_dx9s_model_colour(second, OTHER), "it stays");
    }
}
