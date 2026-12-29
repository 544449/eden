//! The props' effects and their sounds.

use std::time::Instant;

use eden_client::day_night::lights::Burner;
use eden_client::props::animation::PropAnimation;
use eden_client::props::effects::PropEffects;

use super::PropClock;
use super::binding::{EffectStages, ModelBatches, dimmed};
use super::occlusion::{refill_batch, unseen};
use super::recolour::TeamPaint;

/// The most started sequence sounds kept between two
/// [`PropClock::take_sounds`] (a viewer whose audio never asks drops the
/// oldest). Eden's bound: the client plays each sound the frame it starts,
/// with no queue. The ambient loops are kept apart and never dropped.
pub(super) const MAX_PENDING_SOUNDS: usize = 256;

/// Uploads an effect `texture` to `scene`: queued for the next frame's
/// start (`eden_mapdraw::scene_texture::queue`), or with a wait when `waits` (a
/// scene whose frames do not submit the queue).
fn effect_texture(
    scene: &mut eden_render::Scene,
    texture: &eden_client::scene::geometry::SceneTexture,
    waits: bool,
) -> Result<eden_render::AtlasId, eden_render::RenderError> {
    if waits {
        eden_mapdraw::scene_texture::upload(scene, texture)
    } else {
        eden_mapdraw::scene_texture::queue(scene, texture)
    }
}

impl PropClock {
    /// A clock with no props, only `effects` (the
    /// pregame scene's clouds and cloth, `eden_client::scene::effects`):
    /// [`PropClock::animate`] advances them and [`PropClock::feed_effects`]
    /// draws them, as a map's.
    pub fn effects_only(effects: PropEffects) -> Self {
        Self {
            effects,
            upload_waits: true,
            ..Self::default()
        }
    }

    /// The pregame scene's models that move or turn
    /// (`eden_client::SceneGeometry::animation`), one instance each, with
    /// each instance's scene parts in part order: [`PropClock::animate`]
    /// poses them every frame, unjittered, as the client does each drawn scene
    /// model.
    pub fn set_scene_poses(
        &mut self,
        animation: PropAnimation,
        ids: Vec<Vec<eden_render::PartId>>,
    ) {
        if !animation.is_empty() {
            let (moving, billboard) = animation.census();
            eden_base::report(&format_args!(
                "scene models posed per frame: {} ({moving} moving, {billboard} billboard)",
                animation.instance_count()
            ));
        }
        self.animation = animation;
        self.ids = ids;
    }

    /// The effects themselves, for a pregame chapter to re-place
    /// one on the character (`eden_client::scene::effects::place_breath`).
    pub const fn effects_mut(&mut self) -> &mut PropEffects {
        &mut self.effects
    }

    /// The cloud sprites the effects draw now, facing `eye` (a log line's).
    pub fn effect_sprites(&self, eye: [f32; 3]) -> usize {
        self.effects
            .draws(eye)
            .iter()
            .flat_map(|draw| &draw.clouds)
            .map(|cloud| cloud.sprites.len())
            .sum()
    }

    /// Records the scene part `upload_map` just loaded for the next
    /// `MapProps::part` index.
    pub fn loaded(&mut self, id: eden_render::PartId) {
        self.pending.push(id);
    }

    /// The props' particle clouds and lightning.
    pub const fn effects(&self) -> &PropEffects {
        &self.effects
    }

    /// Map prop `prop_index`'s placed sounds played (`on`, the default) or not;
    /// returns the effect instances it set (0: its model places no sound). The
    /// viewer-wide switch is `set_effect_kind(EffectKind::Sounds, on)`.
    pub fn set_prop_sound(&mut self, prop_index: usize, on: bool) -> usize {
        self.effects.set_prop_effect(
            prop_index,
            eden_client::props::effects::EffectKind::Sounds,
            on,
        )
    }

    /// The props' placed sounds the frames since the
    /// last call started (`PropEffects::take_sounds`), for the audio's world
    /// frame.
    /// The ambient loops started come first.
    pub fn take_sounds(&mut self) -> Vec<eden_client::props::effects::PropSound> {
        let mut out = std::mem::take(&mut self.ambient);
        out.append(&mut self.sounds);
        out
    }

    /// The props whose running ambient loops stop (their sounds switched
    /// off since the last call), for `Audio::stop_props`.
    pub fn take_sound_stops(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.ambient_stops)
    }

    /// The ambient loops of every prop whose sounds are on and not started,
    /// and the stops of every prop switched off since
    /// (`PropEffects::start_ambient_sounds`). A prop switched off before its
    /// pending start was taken loses the start instead (it never played),
    /// so each prop has one start or one stop pending at most.
    pub(super) fn start_ambient(&mut self) {
        let (started, stops) = self.effects.start_ambient_sounds();
        for prop in stops {
            let pending = self.ambient.len();
            self.ambient.retain(|s| s.prop_index != prop);
            if self.ambient.len() == pending && !self.ambient_stops.contains(&prop) {
                self.ambient_stops.push(prop);
            }
        }
        self.ambient.extend(started);
    }

    /// `kind` drawn (`on`) or not for map prop `prop_index`; returns the effect
    /// instances it set (0: the prop has none of its model's effects).
    pub fn set_prop_effect(
        &mut self,
        prop_index: usize,
        kind: eden_client::props::effects::EffectKind,
        on: bool,
    ) -> usize {
        self.effects.set_prop_effect(prop_index, kind, on)
    }

    /// Item `index` of `kind` (one cloud, one bolt) drawn (`on`) or not for map
    /// prop `prop_index`; returns the effect instances it set.
    pub fn set_prop_effect_item(
        &mut self,
        prop_index: usize,
        (kind, index): (eden_client::props::effects::EffectKind, usize),
        on: bool,
    ) -> usize {
        self.effects
            .set_prop_effect_item(prop_index, (kind, index), on)
    }

    /// `kind` drawn for every prop (`on`, the default) or for none.
    pub const fn set_effect_kind(
        &mut self,
        kind: eden_client::props::effects::EffectKind,
        on: bool,
    ) {
        self.effects.set_kind(kind, on);
    }

    /// Joins the map's scattered emitters (`MapFoliage::effects`: rain,
    /// ground splashes), which load after the placed props, to the props'
    /// effects; their textures upload now when the first
    /// [`PropClock::feed_effects`] has already run.
    pub fn add_effects(
        &mut self,
        scene: &mut eden_render::Scene,
        more: &eden_client::props::effects::PropEffects,
    ) {
        if more.is_empty() {
            return;
        }
        eden_base::report(&format_args!(
            "scattered emitters (rain, splashes): {} instances of {} models, each only inside \
             its mip's keep radius",
            more.instance_count(),
            more.models().count()
        ));
        if self.effect_stages.is_some() {
            for model in more.models() {
                for texture in model.textures() {
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        self.effect_textures.entry(texture.file_id())
                        && let Ok(id) = effect_texture(scene, texture, self.upload_waits)
                    {
                        slot.insert(id);
                    }
                }
            }
        }
        self.effects.extend(more.clone());
        self.effect_batches.clear();
    }

    /// Uploads with the map what the effects draw with, their textures and
    /// their cloth, and tells `scene` the kinds of their particles, for
    /// `Scene::prepare_pipelines` to build. Without it the first
    /// [`PropClock::feed_effects`] uploads, and that frame's record builds.
    pub fn load_effects(&mut self, scene: &mut eden_render::Scene, mod2x: bool) {
        if !self.effects.is_empty() {
            self.ready_effects(scene, mod2x);
        }
        scene.set_particle_kinds(
            self.effect_batches
                .iter()
                .flat_map(|looks| looks.clouds.iter().chain(&looks.lightnings))
                .flatten(),
        );
    }

    /// The effects' upload, once a map, and their batches' templates, again
    /// after [`PropClock::add_effects`].
    fn ready_effects(&mut self, scene: &mut eden_render::Scene, mod2x: bool) {
        if self.effect_stages.is_none() {
            self.upload_effects(scene, mod2x);
        }
        if let Some(EffectStages(stages)) = self.effect_stages.as_ref()
            && self.effect_batches.len() != self.effects.models().count()
        {
            self.effect_batches = self
                .effects
                .models()
                .map(|model| ModelBatches::new(model, stages, &self.effect_textures))
                .collect();
        }
    }

    /// Poses the props' cloth pieces, and hands their cloud sprites and
    /// lightning ribbons (facing `eye`)
    /// to the scene, each through its material's stage program, uploading
    /// the materials' textures on the first call; `EDEN_PARTICLES=0` draws
    /// none. The fires among the clouds drawn are shown to `lights`.
    pub fn feed_effects(
        &mut self,
        scene: &mut eden_render::Scene,
        eye: [f32; 3],
        mod2x: bool,
        lights: Option<&mut crate::day_lights::Shown>,
    ) {
        let started = Instant::now();
        self.feed_effects_now(scene, eye, mod2x, lights);
        self.spent.1 = started.elapsed();
    }

    /// The effects' textures and the cloth into `scene`, once a map.
    fn upload_effects(&mut self, scene: &mut eden_render::Scene, mod2x: bool) {
        for model in self.effects.models() {
            for texture in model.textures() {
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    self.effect_textures.entry(texture.file_id())
                    && let Ok(id) = effect_texture(scene, texture, self.upload_waits)
                {
                    slot.insert(id);
                }
            }
        }
        let mut stages = eden_mapdraw::stage_map::StageMapper::new(scene, mod2x);
        self.upload_cloth(scene, &mut stages);
        self.effect_stages = Some(EffectStages(stages));
        // The kept `271`s reach the cloth uploaded just now (the bind
        // coloured the posed parts).
        // A `272`'s team colour after, as at the bind.
        let colours: Vec<(u16, TeamPaint)> = self
            .colours
            .iter()
            .map(|(&t, &colour)| {
                (
                    t,
                    TeamPaint {
                        colour,
                        emblem: None,
                    },
                )
            })
            .chain(self.teams.iter().map(|(&t, p)| (t, p.clone())))
            .collect();
        for (tag, paint) in colours {
            let colour = paint.colour;
            let emblem = paint.emblem.as_ref().map(|(k, i)| (*k, i.as_ref()));
            let cloth = self.recolour(tag, (colour, emblem), None, scene);
            if cloth > 0 {
                eden_base::report(&format_args!(
                    "prop tag {tag}: colour {colour}: {cloth} cloth pieces recoloured"
                ));
            }
        }
    }

    /// [`PropClock::feed_effects`], untimed.
    fn feed_effects_now(
        &mut self,
        scene: &mut eden_render::Scene,
        eye: [f32; 3],
        mod2x: bool,
        mut lights: Option<&mut crate::day_lights::Shown>,
    ) {
        // The dev menu's "Props" off: no cloth, no particles ([`show_props`]).
        if self.effects.is_empty() || self.props_off.is_some() {
            return;
        }
        self.ready_effects(scene, mod2x);
        // Only the poses whose inputs changed (an instance out
        // of view did not step: the scene keeps its last pose).
        for pose in self.effects.changed_cloth_poses() {
            let id = u32::try_from(pose.instance).unwrap_or(u32::MAX);
            self.cloth.pose(scene, id, &pose.palettes, pose.bounds);
        }
        let Some(EffectStages(stages)) = self.effect_stages.as_ref() else {
            return;
        };
        if !eden_mapdraw::particle_draw::particles_on() {
            return;
        }
        if lights.is_some() {
            for (looks, model) in self.effect_batches.iter_mut().zip(self.effects.models()) {
                let things = &looks.things;
                looks.flames.get_or_insert_with(|| {
                    let mut flames = crate::day_lights::flames_of(model, stages.mod2x());
                    for (flame, thing) in flames.iter_mut().zip(things) {
                        flame.take_if(|_| thing.is_some());
                    }
                    flames
                });
            }
        }
        // Last frame's batches back from the scene, refilled in
        // place: their sprite and triangle lists keep their allocations.
        let mut spare = scene.take_prop_particles();
        let mut batches = Vec::with_capacity(spare.len());
        let mut refill = |template: &eden_render::scene::particles::ParticleBatch| {
            refill_batch(&mut spare, template)
        };
        // The sprites straight from the simulation into the batch
        // (the client's per-cloud lists were built only to be copied here).
        let looks_of = &self.effect_batches;
        let lit_clouds = &self.lit_clouds;
        let view = self.effects_view;
        self.effects.for_each_item(eye, &mut |item| match item {
            eden_client::props::effects::EffectItem::Cloud {
                instance,
                model,
                cloud,
                scattered,
                reach,
                bounds,
                sprites,
            } => {
                let looks = looks_of.get(model);
                let flame = lights
                    .as_ref()
                    .and_then(|_| looks?.flames.as_ref()?.get(cloud)?.as_ref());
                if scattered && flame.is_none() && unseen(view.as_ref(), bounds) {
                    return;
                }
                if let Some(Some(template)) = looks.and_then(|looks| looks.clouds.get(cloud)) {
                    let halve = looks.and_then(|l| l.halved.get(cloud)) == Some(&true);
                    let mut out = refill(template);
                    out.under = lit_clouds.get(&(instance, cloud)).cloned();
                    let thing = looks.and_then(|l| l.things.get(cloud)?.as_ref());
                    if let Some(dark) =
                        thing.and_then(|(thing, share)| dimmed(thing, share * self.dim))
                    {
                        out.material = dark;
                    }
                    let sparks = flame.filter(|_| scattered);
                    let mut glow = 0.0;
                    out.sprites.extend(sprites.map(|s| {
                        glow += sparks.map_or(0.0, |flame| flame.glow(&s));
                        eden_mapdraw::particle_draw::sprite(&if halve { s.halved() } else { s })
                    }));
                    if let (Some(lights), Some(flame)) = (lights.as_deref_mut(), flame) {
                        let centres = out.sprites.iter().map(|s| s.centre);
                        let burner = Burner::Cloud(instance, cloud);
                        let flame = (&flame.draw, burner);
                        lights.see(flame, (centres, reach), scattered.then_some(glow));
                    }
                    batches.push(out);
                }
            }
            eden_client::props::effects::EffectItem::Bolts {
                model,
                lightning,
                triangles,
            } => {
                if let Some(Some(template)) = looks_of
                    .get(model)
                    .and_then(|looks| looks.lightnings.get(lightning))
                {
                    let mut out = refill(template);
                    out.triangles.extend(
                        triangles
                            .iter()
                            .map(eden_mapdraw::particle_draw::bolt_vertex),
                    );
                    batches.push(out);
                }
            }
        });
        eden_mapdraw::particle_draw::dim_sprites(&mut batches, self.dim);
        scene.set_prop_particles(batches);
    }
}
