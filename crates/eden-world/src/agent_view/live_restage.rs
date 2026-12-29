//! Per-frame part effects: the effect frame, highlights, restaging an effect (and a binary one).

use super::effects::{HIGHLIGHT_SECONDS, model_effects};
use super::{
    AgentLoader, EFFECT_DAMAGE, EFFECT_HOVER, GHOST_ID_BASE, Inner, Live, ModelEffects,
    SOLID_TEXTURE_SIDE, agent_blit, effect_key,
};

impl Live {
    /// The hover agent drawn with model effect 5 (the hover adds
    /// model effect 5 to the root), the one it
    /// left back on its own materials.
    ///
    /// The damage flash the same way: model effect 8 on each agent
    /// [`Live::highlight`] lit, until its 0.15 s trigger `0xd`;
    /// a hovered agent that flashes draws both keys' layers (`effect_key(&[5,
    /// 8])`, the added effects stacking).
    pub(super) fn effect_frame(
        &mut self,
        inner: &Inner,
        scene: &mut eden_render::Scene,
        dt: f32,
    ) -> Result<(), eden_render::RenderError> {
        self.flashes.retain(|_, left| {
            *left -= dt;
            *left > 0.0
        });
        let drawn = |id: u32| id < GHOST_ID_BASE && self.world.placement(id).is_some();
        let hover = self.forced_hover.or(self.hover).filter(|&id| drawn(id));
        let mut want: eden_core::ids::IdMap<u32> = eden_core::ids::IdMap::new();
        for &id in hover.iter().chain(self.flashes.keys()) {
            if !drawn(id) || want.contains_key(&id) {
                continue;
            }
            let ids = [
                if hover == Some(id) { EFFECT_HOVER } else { 0 },
                if self.flashes.contains_key(&id) {
                    EFFECT_DAMAGE
                } else {
                    0
                },
            ];
            want.insert(id, effect_key(&ids));
        }
        if want == self.effects_drawn {
            return Ok(());
        }
        if !want.is_empty() {
            // Read with the map ([`agents_on`]); here only after a reset.
            self.effects.get_or_init(|| model_effects(&inner.loader));
        }
        let mut drawn = std::mem::take(&mut self.effects_drawn);
        let restaged = restage_keys(&mut drawn, want, |id, key_on| {
            self.restage_effect(&inner.loader, scene, id, key_on)
        });
        self.effects_drawn = drawn;
        restaged?;
        self.hover_drawn = hover;
        Ok(())
    }

    /// A highlight (from a damage effect): unless already lit, model effect 8
    /// on and trigger `0xd` in [`HIGHLIGHT_SECONDS`] ([`Live::effect_frame`]
    /// draws it). **Eden's**: the client lights it only while the UI is
    /// visible; the UI is taken as visible.
    pub(super) fn highlight(&mut self, agent: u32) {
        if agent >= GHOST_ID_BASE || self.world.placement(agent).is_none() {
            return;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = self.flashes.entry(agent) {
            slot.insert(HIGHLIGHT_SECONDS);
            if self.debug_cast.is_some() {
                eden_base::report(&format_args!(
                    "cast: agent {agent}: damage flash (effect 8) on"
                ));
            }
        }
    }

    /// Restages `agent`'s parts under effect `key` (`on`), or back on their
    /// own materials: each layered material rebuilt with the key's layers
    /// appended (`AgentModel::part_stages_with`); a material the client
    /// keeps (binary, exempt) is never touched.
    pub(super) fn restage_effect(
        &mut self,
        loader: &AgentLoader,
        scene: &mut eden_render::Scene,
        agent: u32,
        key_on: (u32, bool),
    ) -> Result<(), eden_render::RenderError> {
        let Some((_, index)) = self.world.placement(agent) else {
            return Ok(());
        };
        self.restage_effect_on(loader, scene, (agent, index), key_on)
    }

    /// [`Live::restage_effect`] on model slot `index`: a despawned agent's
    /// revert names the slot it was drawn with, which the scene no longer
    /// holds for it.
    pub(super) fn restage_effect_on(
        &mut self,
        loader: &AgentLoader,
        scene: &mut eden_render::Scene,
        (agent, index): (u32, usize),
        (key, on): (u32, bool),
    ) -> Result<(), eden_render::RenderError> {
        let Some(effects) = self.effects.get().cloned().flatten() else {
            return Ok(());
        };
        for (texture, texels) in effects.solid_textures(key) {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.uploaded.entry(texture) {
                slot.insert(scene.queue_atlas(SOLID_TEXTURE_SIDE, SOLID_TEXTURE_SIDE, &texels)?);
            }
        }
        let appended = effects.appended(key);
        let (Some(model), Some(stages)) = (self.world.model(index), self.stages.as_mut()) else {
            return Ok(());
        };
        let mod2x = stages.mod2x();
        let composited = self.composited_parts.get(&index);
        let atlases = &self.composited;
        // A painted gadget samples its colour copy.
        let painted = &self.painted;
        let is_painted = painted.get(&agent).is_some_and(|p| p.copy.is_some());
        let slot = usize::try_from(agent).unwrap_or(usize::MAX);
        for (i, (_, part)) in self.layer.parts_of(agent).into_iter().enumerate() {
            let Some(effect) = model.part_stages_with(i, &appended, mod2x) else {
                continue;
            };
            let program = if on {
                Some(effect.as_ref().map_err(|e| *e))
            } else {
                model.part_stages(i, mod2x)
            };
            stages.uv.forget(part);
            if program.is_some_and(|p| p.is_err()) {
                // The base refuses: back to the legacy draw.
                let _live = scene.set_stages(part, None);
                let _live = scene.set_later_passes(part, Vec::new());
            } else if is_painted || composited.and_then(|c| c.get(i)) == Some(&true) {
                stages.apply_composited(scene, part, program, &self.uploaded, &|blit| {
                    agent_blit(painted, atlases, (agent, index), blit)
                });
            } else {
                stages.apply(scene, part, program, &self.uploaded);
            }
            stages.uv.pose_with(part, slot);
        }
        self.restage_binary_effect(loader, scene, (agent, index), (key, on), &effects);
        Ok(())
    }

    /// [`Live::restage_effect`]'s binary half: each translated part whose
    /// `.amat` the key names is drawn by the effect's replacement technique
    /// (the AMET record's `.amat`, its layer list, and its constants — the
    /// effect table's `"color"`), or back by its own. A part on the stage path
    /// keeps its material (not ported).
    pub(super) fn restage_binary_effect(
        &mut self,
        loader: &AgentLoader,
        scene: &mut eden_render::Scene,
        (agent, index): (u32, usize),
        (key, on): (u32, bool),
        effects: &ModelEffects,
    ) {
        let (Some(model), Some(dx9s)) = (self.world.model(index), self.dx9s.as_mut()) else {
            return;
        };
        let global = eden_client::part_stages::model_clock_ticks(self.model_clock);
        let tick = self
            .world
            .pose_tick(agent)
            .unwrap_or(eden_client::part_stages::NO_SEQUENCE_TICK);
        let atlases = &self.composited;
        let painted = &self.painted;
        let blit = |slot: u8| agent_blit(painted, atlases, (agent, index), slot);
        let textures: eden_mapdraw::dx9s_map::scene::AgentTextures<'_> =
            (&self.uploaded, &self.uploaded_cubes, &blit);
        let appended = effects.appended(key);
        let effect_flags = effects.appended_flags(key);
        let composited = self.composited_parts.get(&index);
        for (i, (_, part)) in self.layer.parts_of(agent).into_iter().enumerate() {
            let Some(technique) = model.part_dx9s(i) else {
                continue;
            };
            let blob = technique.amat_file.is_none();
            if !on {
                dx9s.apply_agent(scene, part, (model, i), textures, (global, tick));
                if blob {
                    let _live = scene.set_translated_later_passes(part, Vec::new());
                }
                continue;
            }
            // A layered pixel-shader part (the blob's, no
            // `.amat`) keeps its blob passes while an effect is on: the
            // stage path lost the part's alpha cut and lighting. Glow: the
            // client's material then is the effect material, created
            // with the glow as pass 1; Eden draws that pass
            // after the blob's DX9S pass 0 (`Scene` later pass, behind the
            // part's DX9S splice). Its pass 0 (layer 1 lit by the diffuse) is
            // not modelled: the blob's own stays.
            if blob {
                let composite = composited.and_then(|c| c.get(i)) == Some(&true);
                let glow = self.stages.as_ref().and_then(|mapper| {
                    let pass = model.part_ps_glow(i, &appended, effect_flags)?.ok()?;
                    let atlas = |b: u8| blit(b);
                    let composite: Option<&dyn Fn(u8) -> Option<eden_render::AtlasId>> =
                        composite.then_some(&atlas);
                    let see_through = technique
                        .passes
                        .first()
                        .is_some_and(|pass| pass.state.blend == Some(OVER));
                    mapper.glow_pass((&pass, see_through), &self.uploaded, composite)
                });
                let _live = scene.set_translated_later_passes(part, glow.into_iter().collect());
                continue;
            }
            let Some(record) = technique
                .amat_file
                .and_then(|amat| effects.binary(key, amat))
            else {
                continue;
            };
            let passes = self
                .effect_passes
                .entry(record.amat)
                // Read on first use, once each.
                .or_insert_with(|| loader.load_effect_passes(record.amat));
            let Some(passes) = passes.clone() else {
                continue;
            };
            let replaced = technique.replaced(passes, &record.layers, &|n| effects.named(n));
            let constant = |name: &str| {
                record
                    .constants
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|&(_, value)| value)
                    .or_else(|| model.part_constant(i, name, global, tick))
            };
            dx9s.apply_agent_technique(scene, part, (model, i, &replaced), textures, &constant);
        }
    }
}

/// `SRCALPHA` / `INVSRCALPHA` as a pass's `(SRCBLEND, DESTBLEND)`: its alpha is
/// how much of what is behind it the piece covers.
const OVER: (u32, u32) = (5, 6);

/// Moves the drawn effect keys `drawn` to `want` through
/// `step(agent, (key, on))`: first each drawn key that goes (`on` false),
/// then each new key that comes (`on` true); then `drawn` becomes `want`.
/// The first failing step's error returns at once and `drawn` stays as it
/// was, so the next frame tries again.
fn restage_keys<E>(
    drawn: &mut eden_core::ids::IdMap<u32>,
    want: eden_core::ids::IdMap<u32>,
    mut step: impl FnMut(u32, (u32, bool)) -> Result<(), E>,
) -> Result<(), E> {
    for (&id, &key) in drawn.iter() {
        if want.get(&id) != Some(&key) {
            step(id, (key, false))?;
        }
    }
    for (&id, &key) in &want {
        if drawn.get(&id) != Some(&key) {
            step(id, (key, true))?;
        }
    }
    *drawn = want;
    Ok(())
}

#[cfg(test)]
mod restage_tests {
    use super::restage_keys;

    /// A failing step leaves the drawn set as it was (the old keys), so the
    /// next frame restages again; a passing walk takes each changed key off
    /// then on and leaves the drawn set the wanted one. **Fails if** a
    /// failure leaves the drawn set emptied or half-moved.
    #[test]
    fn a_failing_step_leaves_the_drawn_set_as_it_was() {
        let mut old = eden_core::ids::IdMap::new();
        old.insert(1, 5);
        old.insert(2, 8);
        let mut want = eden_core::ids::IdMap::new();
        want.insert(2, 8);
        want.insert(3, 5);
        let mut drawn = old.clone();
        let failed = restage_keys(&mut drawn, want.clone(), |_, _| Err("atlas full"));
        assert_eq!(failed, Err("atlas full"));
        assert_eq!(drawn, old, "the old drawn set");
        let mut steps = Vec::new();
        let ok: Result<(), ()> = restage_keys(&mut drawn, want.clone(), |id, key_on| {
            steps.push((id, key_on));
            Ok(())
        });
        assert_eq!(ok, Ok(()));
        assert_eq!(steps, [(1, (5, false)), (3, (5, true))]);
        assert_eq!(drawn, want);
    }
}
