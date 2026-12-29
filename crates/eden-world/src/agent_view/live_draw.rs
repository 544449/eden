//! The drawn agents' scene sync and paint: the drawn set's sync, the detached view's hiding, the agents' and copies' paints, reprogramming, and the gadget and link marks.

use super::{
    AgentFrame, AgentKind, AgentLoader, AgentPaint, AgentPainted, GHOST_ID_BASE, Inner, Instant,
    Live, agent_blit, link_agent_id, link_of, report_model_load, timing_reports,
};
use eden_client::pick::WALK_MARKER_MODEL;
use eden_figures::doll_draw::hide_by_tracks;

impl Live {
    /// Takes `frames` into the drawn set: spawns, despawns, uploads.
    pub(super) fn sync(
        &mut self,
        inner: &Inner,
        scene: &mut eden_render::Scene,
        frames: &[AgentFrame],
        mod2x: bool,
    ) -> Result<(), eden_render::RenderError> {
        // A new kind's model loads on the window's worker; its agents spawn
        // when it is back (`model_loads`). An effect's ghost takes the model
        // its effect loaded.
        // The local player's model loads here, at once, as the
        // client builds its agent (`Live::follow_target`).
        let player = self.player_id();
        let player_key = frames
            .iter()
            .find(|f| Some(f.agent_id) == player)
            .map(AgentFrame::key);
        // The model slot of each agent drawn with an effect, read before the
        // sync forgets a despawned agent's placement: its revert needs it.
        let effect_models: eden_core::ids::IdMap<usize> = self
            .effects_drawn
            .keys()
            .filter_map(|&id| Some((id, self.world.placement(id)?.1)))
            .collect();
        let loads = &mut self.loads;
        let handoff = &mut self.effect_handoff;
        let report = self.world.sync_ready(
            |key| {
                if let AgentKind::Npc { model_file_id } = &key.kind
                    && let Some(model) = handoff.remove(model_file_id)
                {
                    return Some(Ok(model));
                }
                if player_key.as_ref() == Some(key) {
                    return Some(loads.take_now(&inner.loader, key));
                }
                loads.take(&inner.loader, key)
            },
            frames,
        );
        for id in &report.despawned {
            // Its parts are pooled for the next spawn: they go back without
            // effects.
            if let Some(key) = self.effects_drawn.remove(id)
                && let Some(&index) = effect_models.get(id)
            {
                self.restage_effect_on(&inner.loader, scene, (*id, index), (key, false))?;
            }
            if self.hover_drawn == Some(*id) {
                self.hover_drawn = None;
            }
            self.flashes.remove(id);
            // Its parts are pooled: back on the model's own
            // textures and shown.
            if let Some(painted) = self.painted.remove(id) {
                self.reprogram(scene, *id, painted.model);
            }
            for part in self.vis_hidden.remove(id).unwrap_or_default() {
                let _live = scene.set_hidden(part, false);
            }
            self.layer.despawn(scene, *id);
        }
        for &(id, model) in &report.spawned {
            if !self.layer.has_model(model) {
                let began = Instant::now();
                // A linked item casts its agent's shadow (assumed: the client's
                // shadow walks the agent model's links).
                let ghost = id >= GHOST_ID_BASE && link_of(id).is_none();
                self.upload_model(scene, &inner.loader, model, (mod2x, ghost))?;
                if timing_reports() {
                    report_model_load(self.world.model(model), model, began.elapsed());
                }
            }
            self.layer.spawn(scene, id, model);
            // The click's arrow is a sign for the player: the hour does not
            // recolour it.
            if self
                .ghost_of(id)
                .is_some_and(|ghost| ghost.model_file_id == WALK_MARKER_MODEL)
            {
                for (_, part) in self.layer.parts_of(id) {
                    let _live = scene.set_keeps_colour(part, true);
                }
            }
            // Its texture-animated parts scroll on its own clock.
            if let Some(stages) = self.stages.as_mut() {
                let agent = usize::try_from(id).unwrap_or(usize::MAX);
                for (template, part) in self.layer.parts_of(id) {
                    stages.uv.agent_copied(template, part, agent);
                }
            }
        }
        // The living agents and their linked items take
        // the far-shadow cut; gadgets, ground items and
        // effects do not (the cut is the living models').
        for &(id, _) in &report.spawned {
            let owner = link_of(id).map_or(id, |(agent, _)| agent);
            let living = (id < GHOST_ID_BASE || link_of(id).is_some())
                && !self.gadgets.iter().any(|&(gadget, _)| gadget == owner)
                && frames
                    .iter()
                    .find(|frame| frame.agent_id == owner)
                    .is_some_and(|frame| !matches!(frame.kind, AgentKind::GroundItem(_)));
            self.layer.set_agent_caster(scene, id, living);
        }
        self.mark_links();
        self.mark_gadgets();
        // The ground items' pose, the gadgets' colours and the
        // items' dyes, and the agents' hidden parts.
        for frame in frames {
            if matches!(frame.kind, AgentKind::GroundItem(_)) {
                let _new = self.world.set_ground_item(frame.agent_id);
            }
        }
        self.paint_agents(&inner.loader, scene)?;
        // Detached, every part is hidden already: a clip showing one again
        // each frame would rebuild the scene's placement caches each frame.
        if !self.detached {
            self.hide_vis_parts(scene);
        }
        self.hide_detached(scene, frames);
        Ok(())
    }

    /// A detached view draws the map empty: every drawn
    /// agent's parts hidden each frame (spawns included). On the frame it
    /// ends every part it hid is shown again, a pooled one too, except what
    /// a gadget's clip hides.
    pub(super) fn hide_detached(&mut self, scene: &mut eden_render::Scene, frames: &[AgentFrame]) {
        if self.detached {
            for frame in frames {
                for (_, part) in self.layer.parts_of(frame.agent_id) {
                    // Every frame: a respawn shows parts.
                    self.detached_parts.insert(part);
                    let _live = scene.set_hidden(part, true);
                }
            }
            return;
        }
        for part in std::mem::take(&mut self.detached_parts) {
            if !self.vis_hidden.values().any(|parts| parts.contains(&part)) {
                let _live = scene.set_hidden(part, false);
            }
        }
    }

    /// Each drawn agent whose paint changed ([`Live::paints`])
    /// recolours its model's blit texture, on this agent's parts alone
    /// ([`agent_blit`]; every stage and translated pass naming that blit):
    /// - a gadget's colour: the gadget
    ///   takes the texture in blit 2, else blit 1 (the model's texture),
    ///   reverts it (the model's texture revert) and, for a non-zero colour, runs
    ///   the colour-id shift's colour adjustment over it;
    /// - an item's dye: the item's model (a ground
    ///   item) and the composite's update (a linked one)
    ///   recolour blit 1 through the item colour shift `(color, flags,
    ///   material)` unless the item colour is identity; the linked one inside
    ///   its model's dye mask alone.
    ///
    /// One copy per `(file, paint)`. An agent not spawned yet is painted when
    /// it is.
    pub(super) fn paint_agents(
        &mut self,
        loader: &AgentLoader,
        scene: &mut eden_render::Scene,
    ) -> Result<(), eden_render::RenderError> {
        let paints = std::mem::take(&mut self.paints);
        for &(agent, paint) in &paints {
            let current = self.painted.get(&agent).map(|p| p.paint);
            if current == Some(paint) || (current.is_none() && paint.is_none()) {
                continue;
            }
            let Some((_, model)) = self.world.placement(agent) else {
                continue;
            };
            if self.layer.parts_of(agent).is_empty() {
                continue;
            }
            if paint.is_none() {
                self.painted.remove(&agent);
            } else {
                let copy = self.paint_copy(loader, scene, model, paint)?;
                self.painted
                    .insert(agent, AgentPainted { paint, model, copy });
                eden_base::report(&format_args!(
                    "paint: agent {agent}: {paint:?}: blit {:?}",
                    copy.map(|(blit, _)| blit)
                ));
            }
            self.reprogram(scene, agent, model);
            if let Some(&key) = self.effects_drawn.get(&agent) {
                self.restage_effect(loader, scene, agent, (key, true))?;
            }
        }
        self.paints = paints;
        Ok(())
    }

    /// Model `index`'s texture in the first of `paint`'s blit
    /// slots its stage programs name (the model's texture), recoloured by
    /// `paint` and uploaded once per [`AgentPaint::copy_key`]: a colour id through
    /// [`eden_client::maps::mission_map::layers::colour_shift`] (ids past 7 read as
    /// 7), a dye through its `ColorShift`'s 16.16 matrix on `0xAARRGGBB`
    /// texels (the linear colour adjustment).
    pub(super) fn paint_copy(
        &mut self,
        loader: &AgentLoader,
        scene: &mut eden_render::Scene,
        index: usize,
        paint: AgentPaint,
    ) -> Result<Option<(u8, eden_render::AtlasId)>, eden_render::RenderError> {
        use eden_client::maps::mission_map::layers::{LAST_COLOUR, adjust_colours, colour_shift};
        let (Some(model), Some(stages)) = (self.world.model(index), self.stages.as_ref()) else {
            return Ok(None);
        };
        let mod2x = stages.mod2x();
        let found = paint.blits().iter().find_map(|&blit| {
            (0..model.len()).find_map(|i| {
                let program = model.part_stages(i, mod2x)?.ok()?;
                let file = program
                    .blit_slots(blit)
                    .find_map(|slot| *program.textures.get(usize::from(slot))?)?;
                let texture = model.textures().iter().find(|t| t.file_id() == file)?;
                Some((blit, texture))
            })
        });
        let Some((blit, texture)) = found else {
            // No blit-2 texture for the emblem: the plain colour.
            if let AgentPaint::Tabard { colour, .. } = paint {
                return self.paint_copy(loader, scene, index, AgentPaint::Colour(colour));
            }
            return Ok(None);
        };
        let copy = paint.copy_key(texture.file_id(), model.dye_mask());
        if let Some(&atlas) = self.tints.get(&copy) {
            return Ok(Some((blit, atlas)));
        }
        let mut rgba = texture.pixels().to_vec();
        match paint {
            AgentPaint::Colour(colour) => {
                let colour = u8::try_from(colour).unwrap_or(u8::MAX).min(LAST_COLOUR);
                let Some(shift) = colour_shift(colour) else {
                    return Ok(None);
                };
                adjust_colours(&mut rgba, &shift);
            }
            AgentPaint::Item(dye) => {
                if !dye.recolour_rgba(&mut rgba) {
                    return Ok(None);
                }
            }
            AgentPaint::Held(dye) => {
                let mask = model.dye_mask().and_then(|file| loader.load_texture(file));
                let dyed = match &mask {
                    Some(mask) => dye.recolour_masked(
                        &mut rgba,
                        (texture.width(), texture.height()),
                        ((mask.width(), mask.height()), mask.pixels()),
                    ),
                    None => dye.recolour_rgba(&mut rgba),
                };
                if !dyed {
                    return Ok(None);
                }
            }
            // The guild's emblem replaces the texture.
            AgentPaint::Tabard { colour, key } => {
                let Some(image) = self
                    .paint_tabards
                    .get(&key)
                    .and_then(|tabard| loader.team_emblem(colour, tabard))
                else {
                    return Ok(None);
                };
                let atlas = scene.queue_atlas(image.width, image.height, &image.pixels)?;
                self.tints.insert(copy, atlas);
                return Ok(Some((blit, atlas)));
            }
        }
        let atlas = scene.queue_atlas(texture.width(), texture.height(), &rgba)?;
        self.tints.insert(copy, atlas);
        Ok(Some((blit, atlas)))
    }

    /// Agent `agent`'s parts (model `index`'s copies) take their
    /// programs again, its blit slots sampling its gadget colour copy if it
    /// has one ([`agent_blit`]), else its model's: the stage program and the
    /// translated passes, as [`Live::upload_model`] set them on the template.
    pub(super) fn reprogram(&mut self, scene: &mut eden_render::Scene, agent: u32, index: usize) {
        let (Some(model), Some(stages)) = (self.world.model(index), self.stages.as_mut()) else {
            return;
        };
        let mod2x = stages.mod2x();
        let composited = self.composited_parts.get(&index);
        let (atlases, painted) = (&self.composited, &self.painted);
        let is_painted = painted.get(&agent).is_some_and(|p| p.copy.is_some());
        let blit = |slot: u8| agent_blit(painted, atlases, (agent, index), slot);
        let global = eden_client::part_stages::model_clock_ticks(self.model_clock);
        let tick = self
            .world
            .pose_tick(agent)
            .unwrap_or(eden_client::part_stages::NO_SEQUENCE_TICK);
        let slot = usize::try_from(agent).unwrap_or(usize::MAX);
        for (i, (_, part)) in self.layer.parts_of(agent).into_iter().enumerate() {
            let program = model.part_stages(i, mod2x);
            stages.uv.forget(part);
            if is_painted || composited.and_then(|c| c.get(i)) == Some(&true) {
                stages.apply_composited(scene, part, program, &self.uploaded, &blit);
            } else {
                stages.apply(scene, part, program, &self.uploaded);
            }
            stages.uv.pose_with(part, slot);
            if let Some(dx9s) = self.dx9s.as_mut() {
                dx9s.apply_agent(
                    scene,
                    part,
                    (model, i),
                    (&self.uploaded, &self.uploaded_cubes, &blit),
                    (global, tick),
                );
            }
        }
    }

    /// Each drawn agent's parts its own visibility tracks hide now are
    /// hidden, the rest shown (the instance model's visibility tracks → the
    /// model's part visibility; `AgentScene::vis_latch`): a gadget's flag
    /// stand's flag through its deactivated clip (`277` state 0), an NPC's
    /// geosets only one of its sequences shows. Allocates nothing once each
    /// agent's list has grown.
    pub(super) fn hide_vis_parts(&mut self, scene: &mut eden_render::Scene) {
        for id in self.layer.agents() {
            let Some(tracks) = self.world.vis_latch(id) else {
                // A respawn on a model whose tracks hide nothing.
                for part in self.vis_hidden.remove(&id).unwrap_or_default() {
                    let _live = scene.set_hidden(part, false);
                }
                continue;
            };
            let index = self.world.placement(id).map(|(_, index)| index);
            let now = self.vis_hidden.entry(id).or_default();
            now.clear();
            let parts = self.layer.part_ids(id).iter().copied().enumerate();
            let undrawn = &self.undrawn;
            let parts =
                parts.filter(|&(i, _)| !index.is_some_and(|index| undrawn.contains(&(index, i))));
            hide_by_tracks(scene, &tracks, parts, |part| now.push(part));
        }
    }

    /// Each drawn gadget plays its state's clip (`AgentScene::set_gadget`);
    /// a new one reports its model's sequence ids.
    pub(super) fn mark_gadgets(&mut self) {
        for &(id, words) in &self.gadgets {
            let state = words.state;
            if !self.world.set_gadget(id, state) {
                continue;
            }
            let model = self
                .world
                .placement(id)
                .and_then(|(_, index)| self.world.model(index));
            if let Some(model) = model {
                let ids: Vec<String> = model.skeleton().map_or_else(Vec::new, |s| {
                    (0..s.sequence_count())
                        .filter_map(|i| s.sequence(i))
                        .map(|q| format!("{:#010x}", q.id()))
                        .collect()
                });
                eden_base::report(&format_args!(
                    "gadget: agent {id} state {state:?}: sequences [{}], {} cloth pieces",
                    ids.join(", "),
                    model.cloths().len(),
                ));
            }
        }
    }

    /// Each drawn linked item follows its agent's link from now on
    /// (`AgentScene::set_link`); a new one reports its model's link facts.
    pub(super) fn mark_links(&mut self) {
        for &(agent, link, file, _) in &self.links {
            let Some(id) = link_agent_id(agent, link) else {
                continue;
            };
            if !self.world.set_link(id, agent, link) {
                continue;
            }
            let model = self
                .world
                .placement(id)
                .and_then(|(_, index)| self.world.model(index));
            if let Some(model) = model {
                let ids: Vec<String> = model.skeleton().map_or_else(Vec::new, |s| {
                    (0..s.sequence_count())
                        .filter_map(|i| s.sequence(i))
                        .map(|q| format!("{:#010x}", q.id()))
                        .collect()
                });
                eden_base::report(&format_args!(
                    "linked item: agent {agent} link {link} model file {file}: skeleton class \
                     flags {:#x}, sequences [{}], {} cloth pieces; the agent plays {:#x?}",
                    model.skeleton_class_flags(),
                    ids.join(", "),
                    model.cloths().len(),
                    self.world.sequence_id(agent),
                ));
            }
        }
    }
}
