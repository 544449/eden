//! The scene's translated `DX9S` draws:
//! a part whose material's picked technique translated is drawn by
//! [`Dx9sPass`] instead of its stage passes, while the switch is on
//! ([`Scene::set_dx9s_enabled`] selects the stage path for an A/B).
//!
//! The draws keep the queue's band order: a band's translated draws are
//! recorded as one splice right after that band's stage draws (far to near
//! where the band is painter-sorted), so they do not interleave with the
//! stage draws of their own band. Binary materials sit in band 2
//! (`DrawBand::OPAQUE`), where the client draws them in submission order.
//!
//! Not yet: the sun shadow on a translated draw (`dx9s.vert` lights per
//! vertex, as the D3D9 device does; the sun shadow is the stage path's).
//!
//! **The sun-shadow caster of a translated part** ([`Dx9sCaster`]) follows
//! the pass that draws its colour, not the stage path's material: that
//! pass's blend picks the caster list (depth, transmittance, or none),
//! and its program's output alpha ([`crate::dx9s::caster`]) with its alpha
//! test is the cut. The stage path read layer 0 with no test, so a layered
//! crystal bush whose program cuts by layer 1's alpha cast its whole quads
//! (map 52842 model 127119). An alpha the walk
//! cannot state casts nothing, never a quad.
//!
//! Eden-original.

use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};

use super::{
    Scene, SubjectPart,
    record::{PainterKey, far_first},
    types::{PartId, SoftAlpha},
};
use crate::{
    camera::Camera,
    dx9s::draw::{DrawError, Dx9sDraw, Dx9sMaterial, Dx9sPass},
    mesh::DrawBand,
    world_order::Splice,
};

/// The command buffer the splices record into.
type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// A tracked splice recording.
type Record<'a> = Box<dyn FnMut(&mut Builder) -> Result<(), crate::RenderError> + 'a>;

/// [`Splice::new`] or [`Splice::late`].
type MakeSplice<'a> = fn(DrawBand, Record<'a>) -> Splice<'a>;

/// What a translated part casts: its colour-writing pass's blend and cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Dx9sCaster {
    /// The pass's blend, which picks the caster list as a stage part's does.
    pub(super) blend: Option<crate::Blend>,
    /// The silhouette.
    pub(super) cut: CasterCut,
    /// Whether the pass writes depth.
    pub(super) writes_depth: bool,
}

/// A translated part's caster silhouette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum CasterCut {
    /// The whole mesh: the pass neither tests nor blends by alpha.
    Solid,
    /// One texel channel against a reference, as `ShadowCutout` takes it.
    Texel {
        atlas: crate::AtlasId,
        /// The UV set's offset in the part's vertex, bytes.
        uv_offset: u32,
        /// `ShadowCutout::mode`: 1 keeps `>=`, -1 keeps `<=`, 0 no test.
        mode: f32,
        reference: f32,
        /// The output alpha's scale on the channel (the transmittance's `k`).
        scale: f32,
    },
    /// Nothing: no colour-writing pass, or a test no fragment passes.
    Nothing,
    /// Not stated, so not cast (never a quad).
    Refused(&'static str),
}

impl Dx9sCaster {
    /// Whether the part is in either caster list at all.
    pub(super) const fn casts(&self) -> bool {
        matches!(self.cut, CasterCut::Solid | CasterCut::Texel { .. })
    }
}

/// `materials`' caster on `mesh` (the first pass that writes colour decides).
fn caster_of(materials: &[Dx9sMaterial], mesh: &crate::mesh::GpuMesh) -> Dx9sCaster {
    use crate::dx9s::caster::{Keep, OutputAlpha, keep, transmit_scale};
    let Some(pass) = materials
        .iter()
        .find(|m| m.pass_flags & crate::dx9s::draw::PASS_NO_COLOUR == 0)
    else {
        return Dx9sCaster {
            blend: None,
            cut: CasterCut::Nothing,
            writes_depth: false,
        };
    };
    let blend = pass.state.blend.filter(|b| !b.is_identity());
    let translucent = blend.is_some_and(super::casters::translucent_blend);
    let test = pass.state.alpha_test;
    let rule = |cut| Dx9sCaster {
        blend,
        cut,
        writes_depth: pass.depth.write,
    };
    if test.is_none() && !translucent {
        return rule(CasterCut::Solid);
    }
    let alpha = match pass.output_alpha {
        Ok(alpha) => alpha,
        Err(crate::dx9s::caster::AlphaRefusal::TexKill) => {
            return rule(CasterCut::Refused("texkill"));
        }
        Err(crate::dx9s::caster::AlphaRefusal::Coordinate) => {
            return rule(CasterCut::Refused("coordinate"));
        }
        Err(_) => return rule(CasterCut::Refused("alpha")),
    };
    let (greater_equal, reference) = match keep(&alpha, test) {
        Keep::Nothing => return rule(CasterCut::Nothing),
        Keep::All if !translucent => return rule(CasterCut::Solid),
        Keep::All => (None, 0.0),
        Keep::Cut {
            greater_equal,
            reference,
        } => (Some(greater_equal), reference),
    };
    let OutputAlpha::Texel(texel) = alpha else {
        return rule(CasterCut::Refused("constant alpha"));
    };
    if texel.source.channel != crate::dx9s::caster::ALPHA_CHANNEL {
        return rule(CasterCut::Refused("channel"));
    }
    let scale = if translucent {
        match transmit_scale(&texel) {
            Some(scale) => scale,
            None => return rule(CasterCut::Refused("alpha form")),
        }
    } else {
        1.0
    };
    let atlas = pass
        .textures
        .get(usize::from(texel.source.sampler))
        .copied()
        .flatten();
    let (Some(atlas), Some(uv_offset)) = (atlas, mesh.texcoord_offset(texel.source.uv_set)) else {
        return rule(CasterCut::Refused("texture"));
    };
    rule(CasterCut::Texel {
        atlas,
        uv_offset,
        mode: match greater_equal {
            Some(true) => 1.0,
            Some(false) => -1.0,
            None => 0.0,
        },
        reference,
        scale,
    })
}

/// Whether `part` is drawn by its translated passes this frame.
pub(super) fn translated(on: bool, part: &SubjectPart) -> bool {
    on && !part.dx9s.is_empty()
}

/// `material` under `part`'s own depth rule, cull and band (a no-Z-write pass
/// keeps its depth unwritten), as [`Scene::set_dx9s`] draws it.
fn fitted(mut material: Dx9sMaterial, part: &SubjectPart) -> Dx9sMaterial {
    material.depth = part.depth;
    if material.pass_flags & crate::dx9s::draw::PASS_NO_Z_WRITE != 0 {
        material.depth.write = false;
    }
    material.cull = part.cull;
    material.air = crate::world_order::fogs_itself(part.band);
    material
}

impl super::SubjectPart {
    /// Whether the part is hidden while its translated passes build on a
    /// worker ([`Scene::set_dx9s`]): it has none to draw meanwhile.
    /// A part already drawn by translated passes keeps those
    /// until the new ones are built, and is never hidden for them.
    pub(super) fn dx9s_waits(&self) -> bool {
        !self.dx9s_pending.is_empty() && self.dx9s.is_empty()
    }

    /// Whether the part, refused its passes, stays hidden instead of drawing
    /// by the stage path: that would show the texture it bends the scene by.
    fn hides_refused(&self) -> bool {
        self.dx9s_waits() && self.dx9s_pending.iter().any(|m| m.post)
    }
}

/// The parts [`Scene::weather_dx9s`] moves onto their
/// surface twins in one record of a window's scene, at most; and it starts
/// no more while this many parts wait on a worker's build.
const WEATHERED_A_RECORD: usize = 64;
/// See [`WEATHERED_A_RECORD`].
const WEATHERED_IN_FLIGHT: usize = 8;
/// The waiting parts one record prepares at most ([`Scene::poll_dx9s`]): a
/// map's props come in over some frames, none of them long.
const LANDED_A_RECORD: usize = 64;

impl Scene {
    /// Whether the translated passes take the weather's
    /// surfaces or the light of fires now (the pass's receiver has either on).
    fn dx9s_surfaces_on(&self) -> bool {
        self.dx9s.as_ref().is_some_and(Dx9sPass::surfaces_on)
    }

    /// OURS: `material` on its surface twin while the
    /// weather's surfaces or the lights are on (`on`): the same pass, its module
    /// with `surface.glsl` and `point_light.glsl` linked (`Translated::with_surface`), translated once a
    /// module. A pass with an authored vertex program has none (nothing
    /// writes the inputs), nor one whose twin does not translate.
    fn weathered(&self, material: Dx9sMaterial, on: bool) -> Dx9sMaterial {
        if !on || material.authored.is_some() || material.translated.takes_surface() {
            return material;
        }
        let twin = self.dx9s_twins.lock().ok().and_then(|mut twins| {
            twins
                .entry(material.translated.module().clone())
                .or_insert_with(|| material.translated.with_surface().ok())
                .clone()
        });
        match twin {
            Some(translated) => Dx9sMaterial {
                translated,
                ..material
            },
            None => material,
        }
    }

    /// Test hook: the build of `material` on `part`'s mesh counts as failed.
    #[cfg(test)]
    pub(crate) fn fail_dx9s(&self, part: PartId, material: &Dx9sMaterial) {
        if let (Some(pass), Some(held)) = (self.dx9s.as_ref(), self.part(part)) {
            let material = self.weathered(material.clone(), pass.surfaces_on());
            pass.fail(&held.mesh, &fitted(material, held));
        }
    }

    /// Test hook: binds `receiver` to the translated pass alone (a receiver
    /// with the weather's surfaces on, without a weather to turn them on).
    #[cfg(test)]
    pub(crate) fn set_dx9s_receiver(
        &mut self,
        receiver: &crate::shadow::receiver::ShadowReceiver,
    ) -> Result<(), crate::RenderError> {
        match self.dx9s.as_mut() {
            Some(pass) => pass.set_shadow(receiver),
            None => Ok(()),
        }
    }

    /// Whether drawn parts are moving onto their surface
    /// twins over several records (a window's scene; a one-frame shot moves
    /// them all in one record), from the record the weather's surfaces turn
    /// on to the one the last twin is built. Meanwhile the props' block
    /// holds no levels (`shadow::surface::PropFade`), and theirs of the fires no
    /// light (`point_lights::LightFade`), so no part steps from dry to wet or
    /// from dark to lit as its twin lands.
    #[must_use]
    pub(crate) fn dx9s_weather_moving(&self) -> bool {
        self.dx9s_moving
            || (self.dx9s_surfaces_on()
                && !self.dx9s_surfaces
                && self.dx9s.as_ref().is_some_and(Dx9sPass::background))
    }

    /// Whether `part`'s translated passes (drawn or waiting) all carry the
    /// weather's surfaces; `false` for a part with none.
    #[must_use]
    pub fn dx9s_takes_surface(&self, part: PartId) -> bool {
        self.parts
            .binary_search_by_key(&part.0, |held| held.id.0)
            .ok()
            .and_then(|at| self.parts.get(at))
            .is_some_and(|held| {
                let mut passes = held
                    .dx9s_pending
                    .iter()
                    .chain(&held.dx9s_materials)
                    .peekable();
                passes.peek().is_some() && passes.all(|m| m.translated.takes_surface())
            })
    }

    /// The per-pixel surface code cost seconds of
    /// every DX9S-heavy map's load, weather or none, so: once per record. When
    /// the weather's surfaces or the lights turn on, every part drawn by plain translated
    /// passes is queued, and the queue is moved onto the surface twins
    /// ([`Scene::set_dx9s`] with the part's own materials): all at once in a
    /// one-frame shot (their pipelines built side by side first), a few a
    /// record in the window, each part drawing its plain passes until its
    /// twin is built (`SubjectPart::dx9s_waits`). The twins stay when the
    /// weather ends: with no weather they return the pass's own colour.
    fn weather_dx9s(&mut self) {
        let on = self.dx9s_surfaces_on();
        if on && !self.dx9s_surfaces {
            self.dx9s_dry = self
                .parts
                .iter()
                .filter(|part| {
                    part.dx9s_pending
                        .iter()
                        .chain(&part.dx9s_materials)
                        .any(|m| m.authored.is_none() && !m.translated.takes_surface())
                })
                .map(|part| part.id)
                .collect();
            self.dx9s_moving = !self.dx9s_dry.is_empty();
        }
        self.dx9s_surfaces = on;
        if !on {
            self.dx9s_dry.clear();
            return;
        }
        if self.dx9s_dry.is_empty() {
            return;
        }
        let background = self.dx9s.as_ref().is_some_and(Dx9sPass::background);
        let materials_of = |scene: &Self, id: PartId| -> Vec<Dx9sMaterial> {
            scene
                .parts
                .binary_search_by_key(&id.0, |held| held.id.0)
                .ok()
                .and_then(|at| scene.parts.get(at))
                .map_or_else(Vec::new, |held| {
                    if held.dx9s_pending.is_empty() {
                        held.dx9s_materials.clone()
                    } else {
                        held.dx9s_pending.clone()
                    }
                })
        };
        if !background {
            let queued: Vec<(PartId, Vec<Dx9sMaterial>)> = self
                .dx9s_dry
                .iter()
                .map(|&id| (id, materials_of(self, id)))
                .collect();
            let asks: Vec<(PartId, &[Dx9sMaterial])> = queued
                .iter()
                .map(|(id, materials)| (*id, materials.as_slice()))
                .collect();
            if let Err(error) = self.warm_dx9s(&asks) {
                tracing::warn!(%error, "dx9s: a surface twin's pipeline did not build");
            }
        }
        let mut moved = 0_usize;
        while let Some(id) = self.dx9s_dry.pop() {
            let materials = materials_of(self, id);
            if materials.is_empty() {
                continue;
            }
            self.redo_dx9s(id, materials);
            moved = moved.saturating_add(1);
            if background
                && (moved >= WEATHERED_A_RECORD || self.dx9s_waiting >= WEATHERED_IN_FLIGHT)
            {
                break;
            }
        }
    }

    /// Prepares `id`'s translated passes again from `materials` (its own):
    /// [`Scene::set_dx9s`], the animated `grTexTrans` rows carried over. A
    /// refusal leaves the part as it draws.
    fn redo_dx9s(&mut self, id: PartId, materials: Vec<Dx9sMaterial>) {
        // The animated `grTexTrans` rows ride the prepared passes.
        let rows: Vec<Option<crate::dx9s::draw::TexTransRows>> = self
            .parts
            .binary_search_by_key(&id.0, |held| held.id.0)
            .ok()
            .and_then(|at| self.parts.get(at))
            .map_or_else(Vec::new, |held| {
                held.dx9s.iter().map(|p| p.tex_trans().copied()).collect()
            });
        if self.set_dx9s(id, materials).is_ok()
            && let Some(held) = self
                .parts
                .binary_search_by_key(&id.0, |held| held.id.0)
                .ok()
                .and_then(|at| self.parts.get_mut(at))
            && held.dx9s_pending.is_empty()
        {
            for (prepared, rows) in held.dx9s.iter_mut().zip(rows) {
                prepared.set_tex_trans(rows);
            }
        }
    }

    /// So agents do not blink when first hovered: starts the pipelines `materials` would need on
    /// `part`'s mesh on workers, without changing what the part draws, so a
    /// later [`Scene::set_dx9s`] with them finds them built (a model effect's
    /// replacement technique, asked for when the model is uploaded), queued
    /// behind every build a draw waits on. Nothing where records build their
    /// own pipelines (a one-frame shot).
    ///
    /// # Errors
    ///
    /// [`crate::RenderError`] if the pass's cache cannot be read.
    pub fn build_dx9s_later(
        &self,
        part: PartId,
        materials: &[Dx9sMaterial],
    ) -> Result<(), crate::RenderError> {
        let (Some(pass), Ok(at)) = (
            self.dx9s.as_ref().filter(|pass| pass.background()),
            self.parts.binary_search_by_key(&part.0, |held| held.id.0),
        ) else {
            return Ok(());
        };
        let Some(held) = self.parts.get(at) else {
            return Ok(());
        };
        let on = pass.surfaces_on();
        for material in materials {
            let material = self.weathered(material.clone(), on);
            // Speculative: behind every build a draw waits on.
            pass.build_later(
                &held.mesh,
                &fitted(material, held),
                crate::build_queue::Level::Spare,
            )?;
        }
        Ok(())
    }

    /// Whether every pipeline `materials` need on `part`'s mesh is built
    /// (`false` for a part that is not live or a scene without the pass).
    #[must_use]
    pub fn dx9s_built(&self, part: PartId, materials: &[Dx9sMaterial]) -> bool {
        let (Some(pass), Ok(at)) = (
            self.dx9s.as_ref(),
            self.parts.binary_search_by_key(&part.0, |held| held.id.0),
        ) else {
            return false;
        };
        let on = pass.surfaces_on();
        self.parts.get(at).is_some_and(|held| {
            materials.iter().all(|material| {
                let material = self.weathered(material.clone(), on);
                pass.is_ready(&held.mesh, &fitted(material, held))
            })
        })
    }

    /// Whether [`Scene::set_dx9s`] leaves missing pipelines to a worker, the
    /// part hidden meanwhile (a window's scene), and builds none itself.
    #[must_use]
    pub fn builds_dx9s_aside(&self) -> bool {
        self.dx9s.as_ref().is_some_and(Dx9sPass::background)
    }

    /// How many parts wait for a worker's build of their translated passes.
    #[must_use]
    pub const fn dx9s_waiting(&self) -> usize {
        self.dx9s_waiting
    }

    /// Builds the pipelines the [`Scene::set_dx9s`] calls for `parts` will
    /// ask for, on several threads ([`Dx9sPass::warm`]); call it first with
    /// the same parts and materials.
    ///
    /// # Errors
    ///
    /// As [`Dx9sPass::warm`]; `set_dx9s` then builds what is missing.
    pub fn warm_dx9s(
        &self,
        parts: &[(PartId, &[Dx9sMaterial])],
    ) -> Result<crate::dx9s::draw::Warmed, crate::RenderError> {
        let Some(pass) = self.dx9s.as_ref() else {
            return Ok(crate::dx9s::draw::Warmed::default());
        };
        let on = pass.surfaces_on();
        let fitted: Vec<(&crate::mesh::GpuMesh, Dx9sMaterial)> = parts
            .iter()
            .filter_map(|(id, materials)| {
                let at = self
                    .parts
                    .binary_search_by_key(&id.0, |held| held.id.0)
                    .ok()?;
                let held = self.parts.get(at)?;
                Some(materials.iter().map(move |material| {
                    (
                        &held.mesh,
                        fitted(self.weathered(material.clone(), on), held),
                    )
                }))
            })
            .flatten()
            .collect();
        let asks: Vec<(&crate::mesh::GpuMesh, &Dx9sMaterial)> = fitted
            .iter()
            .map(|(mesh, material)| (*mesh, material))
            .collect();
        pass.warm(&asks)
    }

    /// Prepares `materials` (the part's picked technique, pass by pass)
    /// against `part`'s mesh, under the part's own depth rule and cull, and
    /// draws the part with them instead of its stage passes. All or nothing:
    /// a refused pass leaves the part on the stage path. Call after
    /// [`Scene::set_draw_state`] and [`Scene::set_cull`]. Returns whether
    /// `part` named a live part.
    ///
    /// # Errors
    ///
    /// The first pass's [`DrawError`]; the part keeps its stage path.
    pub fn set_dx9s(
        &mut self,
        part: PartId,
        materials: Vec<Dx9sMaterial>,
    ) -> Result<bool, DrawError> {
        let Some(at) = self
            .parts
            .binary_search_by_key(&part.0, |held| held.id.0)
            .ok()
        else {
            return Ok(false);
        };
        let (Some(_), Some(held)) = (self.dx9s.as_ref(), self.parts.get(at)) else {
            return Ok(false);
        };
        // On their surface twins while the weather's
        // surfaces are on.
        let on = self.dx9s_surfaces_on();
        let layered = (materials.iter())
            .any(|m| (m.state.blend).is_some_and(crate::dx9s::vertex::multiplies));
        let fitted: Vec<Dx9sMaterial> = materials
            .into_iter()
            .map(|mut material| {
                if layered {
                    let [.., config] = &mut material.vertex.config;
                    *config |= crate::dx9s::vertex::CONFIG_LAYERED;
                }
                fitted(self.weathered(material, on), held)
            })
            .collect();
        let caster = caster_of(&fitted, &held.mesh);
        // The casters' serial moves; the instanced groups
        // (`SortedGroups`) read no translated pass, so they stay (an agent's
        // passes are set every frame: they were rebuilt per frame, ~0.7 ms at
        // Gadd's with 30 agents). Only when what the part casts
        // changed: an agent's passes are set again every frame with the same
        // caster, and the moved serial dropped every kept shadow plan (the
        // rigid transmittance runs, the indirect rigid share) each frame.
        if held.dx9s_caster != Some(caster) {
            let _ = self.casters.take();
            self.placement_serial = self.placement_serial.wrapping_add(1);
        }
        let (Some(pass), Some(held)) = (self.dx9s.as_ref(), self.parts.get(at)) else {
            return Ok(false);
        };
        // The window builds a missing pipeline on a worker: the part waits,
        // hidden, until `poll_dx9s` finds them all built (else
        // an agent's spawn built its DX9S pipelines on the render thread).
        // A part that already draws translated passes
        // keeps them meanwhile (`SubjectPart::dx9s_waits`): a re-stage (the
        // hover's replacement technique) hid the agent for the frames its
        // pipeline took, the blink on a first hover.
        if pass.background() && !fitted.iter().all(|m| pass.is_ready(&held.mesh, m)) {
            for material in &fitted {
                pass.build_later(&held.mesh, material, crate::build_queue::Level::Waited)?;
            }
            if let Some(held) = self.parts.get_mut(at) {
                held.dx9s_pending = fitted;
                held.dx9s_caster = Some(caster);
            }
            self.dx9s_waiting = self.dx9s_waiting.saturating_add(1);
            self.dx9s_landed = None;
            return Ok(true);
        }
        let prepared = fitted
            .iter()
            .map(|material| pass.prepare(&self.pass, &held.mesh, material))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(held) = self.parts.get_mut(at) {
            if !held.dx9s_pending.is_empty() {
                // It waits no more: counted again, and hidden it cast nothing.
                self.dx9s_landed = None;
                let _ = self.casters.take();
                self.placement_serial = self.placement_serial.wrapping_add(1);
            }
            held.dx9s = prepared;
            held.dx9s_materials = fitted;
            held.dx9s_pending = Vec::new();
            held.dx9s_caster = Some(caster);
            // Recoloured passes of the replaced materials are not these.
            held.dx9s_tinted.clear();
        }
        Ok(true)
    }

    /// Every translated part prepared again for the
    /// pass's new subpass ([`Scene::set_subpass`]): the pipelines built side
    /// by side first ([`Dx9sPass::warm`]), then each part's passes, the
    /// animated `grTexTrans` rows kept. A part still waiting on a worker is
    /// prepared here too (its build landed in the old cache). A refusal
    /// returns the part to the stage path, as [`Scene::poll_dx9s`] does.
    pub(super) fn reprepare_dx9s(&mut self) {
        let Some(pass) = self.dx9s.as_ref() else {
            return;
        };
        let asks: Vec<(&crate::mesh::GpuMesh, &Dx9sMaterial)> = self
            .parts
            .iter()
            .flat_map(|part| {
                part.dx9s_materials
                    .iter()
                    .chain(&part.dx9s_pending)
                    .map(move |material| (&part.mesh, material))
            })
            .collect();
        if asks.is_empty() {
            return;
        }
        if let Err(error) = pass.warm(&asks) {
            tracing::warn!(%error, "dx9s: a pipeline for the new subpass did not build");
        }
        let mut casts_anew = false;
        for held in &mut self.parts {
            casts_anew |= held.dx9s_waits();
            let materials = if held.dx9s_pending.is_empty() {
                std::mem::take(&mut held.dx9s_materials)
            } else {
                std::mem::take(&mut held.dx9s_pending)
            };
            if materials.is_empty() {
                continue;
            }
            let rows: Vec<Option<crate::dx9s::draw::TexTransRows>> =
                held.dx9s.iter().map(|p| p.tex_trans().copied()).collect();
            // Recoloured passes hold pipelines for the old subpass.
            held.dx9s_tinted.clear();
            let prepared = materials
                .iter()
                .map(|material| pass.prepare(&self.pass, &held.mesh, material))
                .collect::<Result<Vec<_>, _>>();
            if let Ok(mut prepared) = prepared {
                for (p, rows) in prepared.iter_mut().zip(rows) {
                    p.set_tex_trans(rows);
                }
                held.dx9s = prepared;
                held.dx9s_materials = materials;
            } else {
                held.dx9s = Vec::new();
                if materials.iter().any(|m| m.post) {
                    // Hidden (`hides_refused`).
                    held.dx9s_pending = materials;
                    casts_anew = true;
                } else if held.dx9s_caster.take().is_some() {
                    casts_anew = true;
                }
            }
        }
        self.dx9s_waiting = 0;
        if casts_anew {
            let _ = self.casters.take();
            self.placements_changed();
        }
    }

    /// The parts whose translated passes were waiting on a worker
    /// ([`Scene::set_dx9s`]): those now built are prepared and drawn, at most
    /// [`LANDED_A_RECORD`] at once. A build that failed or a refusal leaves
    /// its part the passes it draws, or returns it to the stage path; but one
    /// that samples the scene behind it stays hidden, for its stage path would
    /// show the texture it bends the scene by. Once per record.
    pub(super) fn poll_dx9s(&mut self) {
        if let Some(pass) = self.dx9s.as_ref() {
            pass.refresh_settled(&self.pass);
            pass.set_recording(true);
        }
        self.weather_dx9s();
        if let Some(pass) = self.dx9s.as_ref() {
            pass.set_recording(false);
        }
        // The move lasts until its queue is empty and the
        // builds it started have landed.
        self.dx9s_moving = self.dx9s_moving
            && self.dx9s_surfaces
            && (!self.dx9s_dry.is_empty() || self.dx9s_waiting > 0);
        if self.dx9s_waiting == 0 {
            return;
        }
        let Some(pass) = self.dx9s.as_ref() else {
            return;
        };
        // No build has ended since the last look: every part still waits.
        let landed = pass.landed();
        if self.dx9s_landed == Some(landed) {
            return;
        }
        let any_failed = pass.any_failed();
        let (mut waiting, mut taken) = (0_usize, 0_usize);
        let (mut casts_anew, mut came_in) = (false, 0_usize);
        for held in self.parts.iter_mut().filter(|p| !p.dx9s_pending.is_empty()) {
            let mesh = &held.mesh;
            let failed = any_failed && held.dx9s_pending.iter().any(|m| pass.failed(mesh, m));
            if failed && held.hides_refused() {
                continue;
            }
            if !failed
                && (taken >= LANDED_A_RECORD
                    || !held.dx9s_pending.iter().all(|m| pass.is_ready(mesh, m)))
            {
                waiting = waiting.saturating_add(1);
                continue;
            }
            taken = taken.saturating_add(1);
            let prepared = (!failed)
                .then(|| {
                    let pending = held.dx9s_pending.iter();
                    let prepared = pending.map(|m| pass.prepare(&self.pass, mesh, m));
                    prepared.collect::<Result<Vec<_>, _>>().ok()
                })
                .flatten();
            let hidden = held.dx9s_waits();
            if prepared.is_none() && held.hides_refused() {
                continue;
            }
            let pending = std::mem::take(&mut held.dx9s_pending);
            if let Some(prepared) = prepared {
                held.dx9s_tinted.clear();
                held.dx9s = prepared;
                // Kept for `reprepare_dx9s`.
                held.dx9s_materials = pending;
                // Hidden, it was in no caster list.
                casts_anew |= hidden;
                came_in = came_in.saturating_add(usize::from(hidden && !held.waits()));
            } else {
                // Cast by what draws it: its old passes, else the stage rule.
                held.dx9s_caster = (!held.dx9s_materials.is_empty())
                    .then(|| caster_of(&held.dx9s_materials, &held.mesh));
                casts_anew = true;
            }
        }
        self.dx9s_waiting = waiting;
        self.came_in = came_in;
        self.dx9s_landed = (taken < LANDED_A_RECORD).then_some(landed);
        if casts_anew {
            let _ = self.casters.take();
            self.placements_changed();
        }
    }

    /// Turns the translated draws on or off (the A/B against the stage
    /// path). Returns whether they are now on.
    pub fn set_dx9s_enabled(&mut self, on: bool) -> bool {
        self.dx9s_on = on && self.dx9s.is_some();
        // The casters follow whichever path draws the colour.
        let _ = self.casters.take();
        self.placements_changed();
        self.dx9s_on
    }

    /// `part`'s translated caster while its passes draw it; `None` casts by
    /// the stage material.
    pub(super) fn dx9s_caster<'a>(&self, part: &'a SubjectPart) -> Option<&'a Dx9sCaster> {
        part.dx9s_caster.as_ref().filter(|_| self.dx9s_on)
    }

    /// The translated parts' casters against the stage rule they replace,
    /// for the load report: how many parts cast differently.
    #[must_use]
    pub fn dx9s_caster_census(&self) -> Dx9sCasterCensus {
        let mut census = Dx9sCasterCensus {
            on: self.dx9s_on,
            ..Dx9sCasterCensus::default()
        };
        for part in self.parts.iter().filter(|p| p.casts_shadow && !p.hidden) {
            let Some(rule) = part.dx9s_caster.as_ref() else {
                continue;
            };
            census.parts = census.parts.saturating_add(1);
            let stage = stage_outcome(part);
            let pass = pass_outcome(rule);
            let tally = match pass {
                Outcome::None => &mut census.none,
                Outcome::Solid => &mut census.solid,
                Outcome::Cut => &mut census.cut,
                Outcome::Translucent => &mut census.translucent,
            };
            *tally = tally.saturating_add(1);
            if let CasterCut::Refused(why) = rule.cut {
                let count = census.refused.entry(why).or_insert(0);
                *count = count.saturating_add(1);
            }
            // A cut is a change unless it is the stage rule's own (layer 0,
            // UV set 0, its test, unscaled).
            if stage != pass || (pass != Outcome::Solid && !same_cut(part, rule)) {
                census.changed = census.changed.saturating_add(1);
                if stage == Outcome::Solid {
                    census.solid_before = census.solid_before.saturating_add(1);
                }
            }
        }
        census
    }
}

/// Which list, and how, a part casts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    None,
    Solid,
    Cut,
    Translucent,
}

/// The stage path's caster for `part` (`Scene::caster_parts` /
/// `translucent_groups_where`' rule).
fn stage_outcome(part: &SubjectPart) -> Outcome {
    match part.appearance.blend {
        None => {}
        Some(blend) if blend.is_identity() => {}
        Some(blend) if super::casters::translucent_blend(blend) => return Outcome::Translucent,
        Some(_) => return Outcome::None,
    }
    if part.appearance.alpha_test.is_some() && part.appearance.atlas.is_some() {
        Outcome::Cut
    } else {
        Outcome::Solid
    }
}

/// Whether `rule` cuts as the stage rule cuts `part`: the same texture, the
/// UV set 0, the same test (none on a translucent part) and no scale.
fn same_cut(part: &SubjectPart, rule: &Dx9sCaster) -> bool {
    let CasterCut::Texel {
        atlas,
        uv_offset,
        mode,
        reference,
        scale,
    } = rule.cut
    else {
        // No source to compare: the outcome alone says whether it changed.
        return true;
    };
    let (stage_mode, stage_reference) = part.appearance.alpha_test.map_or((0.0, 0.0), |t| {
        (if t.greater_equal { 1.0 } else { -1.0 }, t.reference)
    });
    part.appearance.atlas == Some(atlas)
        && part.mesh.texcoord_offset(0) == Some(uv_offset)
        && (mode - stage_mode).abs() <= f32::EPSILON
        && (reference - stage_reference).abs() <= f32::EPSILON
        && (scale - 1.0).abs() <= f32::EPSILON
}

/// [`Dx9sCaster`]'s list and silhouette.
fn pass_outcome(rule: &Dx9sCaster) -> Outcome {
    if !rule.casts() {
        return Outcome::None;
    }
    match rule.blend {
        Some(blend) if super::casters::translucent_blend(blend) => Outcome::Translucent,
        Some(_) => Outcome::None,
        None if matches!(rule.cut, CasterCut::Texel { .. }) => Outcome::Cut,
        None => Outcome::Solid,
    }
}

/// [`Scene::dx9s_caster_census`]: translated parts by what they cast now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dx9sCasterCensus {
    /// Whether the pass rule is in force (`DX9S_CASTER_ENV`, `Scene::set_dx9s_enabled`).
    pub on: bool,
    /// Casting parts drawn by translated passes.
    pub parts: usize,
    /// Of those, casting nothing.
    pub none: usize,
    /// The whole mesh.
    pub solid: usize,
    /// Cut by the program's alpha, into the depth map.
    pub cut: usize,
    /// Through the transmittance map, by the program's alpha.
    pub translucent: usize,
    /// Parts whose caster differs from the stage rule's (a cut always does:
    /// its alpha is the program's, not layer 0's).
    pub changed: usize,
    /// Of those, ones the stage rule cast whole (the quads).
    pub solid_before: usize,
    /// Parts not cast because their alpha does not resolve, by reason.
    pub refused: std::collections::BTreeMap<&'static str, usize>,
}

impl std::fmt::Display for Dx9sCasterCensus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "shadow casters by the DX9S pass ({}): {} parts; {} cut by the program's alpha, {} \
             translucent, {} whole, {} none; {} changed from the stage rule ({} of them cast \
             whole before); refused:",
            if self.on { "on" } else { "off" },
            self.parts,
            self.cut,
            self.translucent,
            self.solid,
            self.none,
            self.changed,
            self.solid_before,
        )?;
        if self.refused.is_empty() {
            return write!(f, " none");
        }
        for (why, n) in &self.refused {
            write!(f, " {why} {n}")?;
        }
        Ok(())
    }
}

/// Every atlas and cube `parts` name, their translated passes' included:
/// what a cleared subject releases ([`Scene::clear_subject`]).
pub(super) fn named_textures(
    parts: &[SubjectPart],
) -> (
    std::collections::HashSet<crate::AtlasId>,
    std::collections::HashSet<crate::dx9s::cube::CubeId>,
) {
    let mut atlases = super::record::live_atlases(parts);
    let mut cubes = std::collections::HashSet::new();
    for material in parts
        .iter()
        .flat_map(|part| part.dx9s_materials.iter().chain(&part.dx9s_pending))
    {
        atlases.extend(material.textures.iter().copied().flatten());
        cubes.extend(material.cubes.iter().copied().flatten());
    }
    (atlases, cubes)
}

impl Scene {
    /// Whether [`Scene::record`] draws the translated passes.
    #[must_use]
    pub const fn dx9s_enabled(&self) -> bool {
        self.dx9s_on
    }

    /// Uploads a cube texture for translated `dcl_cube` samplers
    /// ([`Dx9sPass::upload_cube`]); `None` without the pass.
    ///
    /// # Errors
    ///
    /// As [`Dx9sPass::upload_cube`].
    pub fn upload_dx9s_cube(
        &mut self,
        width: u32,
        height: u32,
        faces: &[Vec<u8>],
    ) -> Result<Option<crate::dx9s::cube::CubeId>, crate::RenderError> {
        self.dx9s
            .as_mut()
            .map(|pass| pass.upload_cube(width, height, faces))
            .transpose()
    }

    /// The rig the translated draws take, for a caller mapping a material's
    /// light constants (`None` without the pass).
    ///
    /// # Errors
    ///
    /// [`crate::RenderError::Vulkan`] if the rig cannot be read.
    pub fn dx9s_rig(&self) -> Result<Option<crate::light::LightRig>, crate::RenderError> {
        self.dx9s.as_ref().map(Dx9sPass::rig).transpose()
    }

    /// Gives `part`'s translated passes this frame's `grTexTrans` rows, one
    /// per pass (`None` keeps that pass's load-time rows); a texture-animated
    /// part's per-frame feed. Returns whether `part` named
    /// a live part.
    pub fn set_dx9s_tex_trans(
        &mut self,
        part: PartId,
        rows: &[Option<crate::dx9s::draw::TexTransRows>],
    ) -> bool {
        let Ok(at) = self.parts.binary_search_by_key(&part.0, |held| held.id.0) else {
            return false;
        };
        let Some(held) = self.parts.get_mut(at) else {
            return false;
        };
        for (prepared, rows) in held.dx9s.iter_mut().zip(rows) {
            prepared.set_tex_trans(*rows);
        }
        true
    }

    /// `part`'s translated passes read `rgba` as
    /// `grModelColor` (the submodel colour, which the client's
    /// colour animation writes from the material's colour
    /// ramp every frame). A pass
    /// whose registers change is prepared again (its pipeline is cached; the
    /// animated `grTexTrans` rows kept). Returns whether any pass changed.
    pub fn set_dx9s_model_colour(&mut self, part: PartId, rgba: [f32; 4]) -> bool {
        let Ok(at) = self.parts.binary_search_by_key(&part.0, |held| held.id.0) else {
            return false;
        };
        let (Some(pass), Some(held)) = (self.dx9s.as_ref(), self.parts.get_mut(at)) else {
            return false;
        };
        for material in &mut held.dx9s_pending {
            let _ = recolour(material, rgba);
        }
        let mut changed = false;
        for (i, material) in held.dx9s_materials.iter_mut().enumerate() {
            if !recolour(material, rgba) {
                continue;
            }
            changed = true;
            let Some(old) = held.dx9s.get_mut(i) else {
                continue;
            };
            let key = (
                i,
                rgba.map(f32::to_bits),
                material.textures.clone(),
                material.cubes.clone(),
            );
            let rows = old.tex_trans().copied();
            if let Some(cached) = held.dx9s_tinted.get(&key).filter(|c| c.same_pipeline(old)) {
                *old = cached.clone();
                // The cached pass holds the index window it was prepared at;
                // the part may have changed LOD since.
                old.follow_index_window(&held.mesh);
                old.set_tex_trans(rows);
                continue;
            }
            match pass.prepare(&self.pass, &held.mesh, material) {
                Ok(mut prepared) => {
                    if held.dx9s_tinted.len() >= MAX_TINTED {
                        held.dx9s_tinted.clear();
                    }
                    let _ = held.dx9s_tinted.insert(key, prepared.clone());
                    prepared.set_tex_trans(rows);
                    *old = prepared;
                }
                Err(error) => {
                    tracing::warn!(%error, "dx9s: a recoloured pass did not prepare");
                }
            }
        }
        changed
    }

    /// `part`'s translated passes and translated later passes
    /// sample `to` wherever they sampled `from`: a prop's `271` colour copy
    /// (the client's prop colour set recolours the blit texture itself, so every
    /// draw path of the model samples it), and its revert
    /// with the two swapped. A changed pass is prepared again, its animated
    /// `grTexTrans` rows kept; its caster follows. Returns how many passes
    /// changed (`0` for a dead handle or a part with none).
    pub fn swap_dx9s_texture(
        &mut self,
        part: PartId,
        (from, to): (crate::AtlasId, crate::AtlasId),
    ) -> usize {
        let Ok(at) = self.parts.binary_search_by_key(&part.0, |held| held.id.0) else {
            return 0;
        };
        let (Some(pass), Some(held)) = (self.dx9s.as_ref(), self.parts.get_mut(at)) else {
            return 0;
        };
        let swap = |textures: &mut [Option<crate::AtlasId>]| {
            let mut changed = false;
            for texture in textures.iter_mut().filter(|t| **t == Some(from)) {
                *texture = Some(to);
                changed = true;
            }
            changed
        };
        let mut changed = 0_usize;
        for material in &mut held.dx9s_pending {
            changed = changed.saturating_add(usize::from(swap(&mut material.textures)));
        }
        for (i, material) in held.dx9s_materials.iter_mut().enumerate() {
            if !swap(&mut material.textures) {
                continue;
            }
            changed = changed.saturating_add(1);
            let Some(old) = held.dx9s.get_mut(i) else {
                continue;
            };
            let rows = old.tex_trans().copied();
            match pass.prepare(&self.pass, &held.mesh, material) {
                Ok(mut prepared) => {
                    prepared.set_tex_trans(rows);
                    *old = prepared;
                }
                Err(error) => {
                    tracing::warn!(%error, "dx9s: a retextured pass did not prepare");
                }
            }
        }
        for later in &mut held.translated_later {
            changed = changed.saturating_add(usize::from(swap(&mut later.stages.textures)));
        }
        if changed > 0 {
            if held.dx9s_caster.is_some() {
                let materials = if held.dx9s_pending.is_empty() {
                    &held.dx9s_materials
                } else {
                    &held.dx9s_pending
                };
                held.dx9s_caster = Some(caster_of(materials, &held.mesh));
            }
            let _ = self.casters.take();
            self.live_atlases = None;
        }
        changed
    }

    /// How many loaded parts carry translated passes.
    #[must_use]
    pub fn dx9s_parts(&self) -> usize {
        self.parts
            .iter()
            .filter(|part| !part.dx9s.is_empty())
            .count()
    }
}

/// The most recoloured passes a part keeps ([`Scene::set_dx9s_model_colour`];
/// Eden's bound): a ramp's u8 steps per channel, every pass of a part.
const MAX_TINTED: usize = 1024;

/// Writes `rgba` into `material`'s `grModelColor` registers; whether any
/// changed.
fn recolour(material: &mut Dx9sMaterial, rgba: [f32; 4]) -> bool {
    let mut changed = false;
    for (r, slot) in material.constants.iter_mut().enumerate() {
        let held = u32::try_from(r)
            .ok()
            .and_then(|r| 1_u32.checked_shl(r))
            .is_some_and(|bit| material.model_colour & bit != 0);
        #[allow(
            clippy::float_cmp,
            reason = "change detection: any new value re-uploads"
        )]
        let differs = *slot != rgba;
        if held && differs {
            *slot = rgba;
            changed = true;
        }
    }
    changed
}

/// Whether the translated `part` draws whole after the OIT composite, every
/// pass of it: see-through as a whole ([`SoftAlpha::Whole`]), with an over
/// pass that writes depth.
pub(super) fn is_whole(part: &SubjectPart) -> bool {
    part.soft == SoftAlpha::Whole
        && part
            .dx9s
            .iter()
            .any(crate::dx9s::draw::Dx9sPrepared::is_layer)
}

/// Where a translated part goes in its painter-sorted band:
/// `rank(band, late, key, footprint)` is the rank ([`crate::world_order::QueueAt`])
/// of the first draw of its band and phase (the late phase for `late`) that
/// sorts after it ([`far_first`]) and overlaps it, `None` for none (after the
/// band); `key(part)` is its [`PainterKey`], `print(part)` its screen footprint
/// and `overlaps` tests two. `clear` tells whether a part with a footprint may
/// be drawn at the first of a range of ranks instead of the last and look the
/// same. `first_oit` is the first band with a draw for the
/// OIT pair: from it on, a part that is see-through as a whole draws late
/// (`record::phase_order` keeps a staged one's band the same).
pub(super) struct InBand<'r> {
    pub(super) first_oit: Option<DrawBand>,
    pub(super) rank: &'r dyn Fn(DrawBand, bool, PainterKey, [f32; 4]) -> Option<u32>,
    pub(super) clear: &'r dyn Fn(DrawBand, bool, std::ops::Range<u32>, [f32; 4]) -> bool,
    pub(super) key: &'r dyn Fn(&SubjectPart) -> PainterKey,
    pub(super) print: &'r dyn Fn(&SubjectPart) -> [f32; 4],
    pub(super) overlaps: fn([f32; 4], [f32; 4]) -> bool,
}

/// The draw of `prepared`, one of `part`'s translated passes.
pub(super) fn draw_of<'a>(
    part: &'a SubjectPart,
    prepared: &'a crate::dx9s::draw::Dx9sPrepared,
    (map_lights, poses): (&[crate::light::OmniLight], &'a super::poses::PoseFrame),
) -> Dx9sDraw<'a> {
    Dx9sDraw {
        prepared,
        transform: part.transform,
        palette: poses.window(part),
        flag_word: part.mesh.flag_word(),
        unhazed: part.mesh.unhazed(),
        air: crate::world_order::fogs_itself(part.band),
        tex_trans: prepared.tex_trans(),
        lights: super::record::part_lights(map_lights, part, part.bounds),
    }
}

/// How many of `parts` (the visible translated ones) there are, and their
/// splices, under `(camera, extent)`. A band that is not painter-sorted
/// takes one splice holding its draws, recorded right before the next band's
/// first draw. In a painter-sorted band (11: the client
/// sorts every submodel of the bucket back to front, programmable materials
/// with the fixed-function ones) each part goes
/// before the band's first draw after it that overlaps it (`in_band`), parts
/// with the same place sharing a splice; a translated part never moves ahead
/// of a farther translated part it overlaps. With `oit_on`, the blends that
/// write no depth, and those of a part that is see-through as a whole, are
/// late splices, placed among the late draws; with
/// `copies` (the pair, or an MSAA twin's copy) the band's
/// refraction passes are one more, after the band.
#[allow(
    clippy::too_many_lines,
    reason = "the splice kinds in order, each named"
)]
pub(super) fn splices<'a>(
    pass: Option<&'a Dx9sPass>,
    parts: impl Iterator<Item = &'a SubjectPart>,
    (camera, extent, [oit_on, copies]): (&'a Camera, [u32; 2], [bool; 2]),
    (map_lights, poses): (&[crate::light::OmniLight], &'a super::poses::PoseFrame),
    in_band: &InBand<'_>,
) -> Vec<Splice<'a>> {
    let Some(pass) = pass else {
        return Vec::new();
    };
    let mut by_band: Vec<(DrawBand, PainterKey, &'a SubjectPart)> = parts
        .map(|part| (part.band, (in_band.key)(part), part))
        .collect();
    by_band.sort_by(|(a, da, _), (b, db, _)| {
        a.cmp(b).then_with(|| {
            if a.sorted_by_distance() {
                far_first(*da, *db)
            } else if a.front_to_back() {
                // The opaque group near first (`record::queue_order`).
                da.0.total_cmp(&db.0)
            } else {
                std::cmp::Ordering::Equal
            }
        })
    });
    let mut out = Vec::new();
    let mut rest = by_band.as_slice();
    while let Some(&(band, _, _)) = rest.first() {
        let run = rest.iter().take_while(|(b, _, _)| *b == band).count();
        let (here, after) = rest.split_at(run);
        rest = after;
        let next = band
            .get()
            .checked_add(1)
            .and_then(DrawBand::new)
            .unwrap_or(band);
        // A posed part (an agent, a posed prop) carries its palette, and an
        // agent its character-light bit.
        // A pass's solid texels go right before it, with its texture's motion.
        let draws_of = |part: &'a SubjectPart| {
            part.dx9s.iter().flat_map(move |prepared| {
                let whole = draw_of(part, prepared, (map_lights, poses));
                let solid = prepared
                    .solid()
                    .map(|prepared| Dx9sDraw { prepared, ..whole });
                solid.into_iter().chain([whole])
            })
        };
        // A refraction pass reads the scene copy the pair pass's start makes:
        // its own splice after the composite, none without a copy.
        // Each part's draws built once per band (their
        // light selection ran three times: for `post` and for each phase).
        let built: Vec<Vec<Dx9sDraw<'a>>> = here
            .iter()
            .map(|&(_, _, part)| draws_of(part).collect())
            .collect();
        let post: Vec<Dx9sDraw<'a>> = built
            .iter()
            .flatten()
            .filter(|draw| draw.prepared.is_post())
            .copied()
            .collect();
        for late in [false, true] {
            // With the pair on, the blends that write no depth (and a whole
            // see-through part's) in their own splices, after the OIT
            // composite (`Splice::late`).
            let mine = |i: usize, draw: &Dx9sDraw<'a>| {
                let whole = in_band.first_oit.is_some_and(|first| band >= first)
                    && here.get(i).is_some_and(|(_, _, part)| is_whole(part));
                let after = whole || draw.prepared.is_late();
                !draw.prepared.is_post() && (oit_on && after) == late
            };
            let places = if band.sorted_by_distance() {
                let drawn = |i: usize| {
                    let mut draws = built.get(i).into_iter().flatten();
                    draws.any(|draw| mine(i, draw))
                };
                places(here, (band, late), &drawn, in_band)
            } else {
                vec![None; here.len()]
            };
            let mut order: Vec<usize> = (0..here.len()).collect();
            order.sort_by_key(|&i| (places.get(i).copied().flatten().unwrap_or(u32::MAX), i));
            let mut cursor = order.as_slice();
            while let Some(&first) = cursor.first() {
                let place = places.get(first).copied().flatten();
                let group = cursor
                    .iter()
                    .take_while(|&&i| places.get(i).copied().flatten() == place)
                    .count();
                let (members, later) = cursor.split_at(group);
                cursor = later;
                let draws: Vec<Dx9sDraw<'a>> = members
                    .iter()
                    .filter_map(|&i| built.get(i).map(|draws| (i, draws)))
                    .flat_map(|(i, draws)| draws.iter().map(move |draw| (i, draw)))
                    .filter(|&(i, draw)| mine(i, draw))
                    .map(|(_, draw)| *draw)
                    .collect();
                if draws.is_empty() {
                    continue;
                }
                let make: MakeSplice<'a> = if late { Splice::late } else { Splice::new };
                let splice = match place {
                    Some(rank) => {
                        untracked(make, band, pass, (camera, extent), draws).with_rank(rank)
                    }
                    None => untracked(make, next, pass, (camera, extent), draws),
                };
                out.push(splice);
            }
        }
        if copies && !post.is_empty() {
            out.push(Splice::post(next, move |builder| {
                pass.record(builder, extent, camera, &post)
            }));
        }
    }
    out
}

/// Each of `here`'s parts (one painter-sorted band, far to near) placed in
/// its band ([`InBand`]), `None` after it; a part never placed ahead of a
/// farther one it overlaps. Those that `drawn` says have a draw there share
/// places where they can ([`share`]).
fn places(
    here: &[(DrawBand, PainterKey, &SubjectPart)],
    (band, late): (DrawBand, bool),
    drawn: &dyn Fn(usize) -> bool,
    in_band: &InBand<'_>,
) -> Vec<Option<u32>> {
    let prints: Vec<[f32; 4]> = here
        .iter()
        .map(|&(_, _, part)| (in_band.print)(part))
        .collect();
    let mut out: Vec<Option<u32>> = Vec::with_capacity(here.len());
    for (i, &(_, at, _)) in here.iter().enumerate() {
        let print = prints.get(i).copied().unwrap_or([0.0; 4]);
        let own = (in_band.rank)(band, late, at, print);
        // `None` (after the band) is the latest place.
        let key = |place: Option<u32>| place.map_or(u64::MAX, u64::from);
        let floor = out
            .iter()
            .zip(&prints)
            .filter(|&(_, &other)| (in_band.overlaps)(print, other))
            .map(|(&place, _)| place)
            .max_by_key(|&place| key(place));
        let place = match floor {
            Some(floor) if key(floor) > key(own) => floor,
            _ => own,
        };
        out.push(place);
    }
    share(&mut out, (&prints, drawn), &|between, print| {
        (in_band.clear)(band, late, between, print)
    });
    out
}

/// Fewer different `places` for the same picture: each one inside a band ends
/// a run of draws recorded together. A part goes to the last place in use
/// before its own when `clear` lets it. The parts it so overtakes are nearer
/// ones it does not overlap: a farther one it does has no later place than its
/// own ([`places`]).
pub(super) fn share(
    places: &mut [Option<u32>],
    (prints, drawn): (&[[f32; 4]], &dyn Fn(usize) -> bool),
    clear: &dyn Fn(std::ops::Range<u32>, [f32; 4]) -> bool,
) {
    let mut parts: Vec<(u32, usize)> = places
        .iter()
        .enumerate()
        .filter_map(|(i, place)| Some((place.filter(|_| drawn(i))?, i)))
        .collect();
    parts.sort_unstable();
    let mut last: Option<u32> = None;
    for (place, i) in parts {
        let (Some(own), Some(&print)) = (places.get_mut(i), prints.get(i)) else {
            continue;
        };
        match last {
            Some(used) if used == place || clear(used..place, print) => *own = Some(used),
            _ => last = Some(place),
        }
    }
}

/// The fewest translated draws in one splice worth an untracked secondary
/// with the OIT pair or on an MSAA twin: each costs the frame two
/// render-pass breaks (`OitPhase::execute_untracked`), a few tracked draws
/// cost less.
const UNTRACKED_MIN_DRAWS: usize = 8;

/// A splice (`make`: [`Splice::new`] or [`Splice::late`]) recording `draws`,
/// untracked while the frame has the OIT phase to execute them in and there
/// are [`UNTRACKED_MIN_DRAWS`] of them (any number on a one-sample twin).
fn untracked<'a>(
    make: MakeSplice<'a>,
    next: DrawBand,
    pass: &'a Dx9sPass,
    (camera, extent): (&'a Camera, [u32; 2]),
    draws: Vec<Dx9sDraw<'a>>,
) -> Splice<'a> {
    let draws = std::rc::Rc::new(draws);
    let tracked = std::rc::Rc::clone(&draws);
    make(
        next,
        Box::new(move |builder| pass.record(builder, extent, camera, &tracked)),
    )
    .with_untracked(move |builder, phase| {
        // A one-sample twin's break is cheap (`OitPhase::cheap_breaks`):
        // every splice untracked there.
        let min = if !phase.has_pair() && phase.cheap_breaks() {
            1
        } else {
            UNTRACKED_MIN_DRAWS
        };
        if draws.len() >= min {
            pass.record_untracked(builder, phase, (extent, camera), &draws)
        } else {
            pass.record(builder, extent, camera, &draws)
        }
    })
}

/// `translated` and the caller's `splices` in one list by band, the
/// translated ones first among equal bands: they follow their band's stage
/// draws, ahead of the sky or water due at the next band. A wrapped splice
/// keeps its untracked (or phase) recording ([`Splice::run_in`]).
pub(super) fn merge<'a>(
    translated: Vec<Splice<'a>>,
    splices: &'a mut [Splice<'_>],
) -> Vec<Splice<'a>> {
    let mut merged = translated;
    merged.extend(splices.iter_mut().map(|splice| {
        let (at, late, copy) = (splice.at(), splice.is_late(), splice.needs_copy());
        let (untracked, reads_depth) = (splice.has_untracked(), splice.reads_depth());
        // Both recordings call into the one wrapped splice.
        let shared = std::rc::Rc::new(std::cell::RefCell::new(splice));
        let tracked = std::rc::Rc::clone(&shared);
        let record = move |builder: &mut _| tracked.borrow_mut().run(builder);
        let wrapped = if copy {
            Splice::post(at.band, record)
        } else if late {
            Splice::late(at.band, record)
        } else {
            Splice::new(at.band, record)
        };
        let wrapped = if reads_depth {
            wrapped.with_phase(move |builder, phase| shared.borrow_mut().run_in(builder, phase))
        } else if untracked {
            wrapped.with_untracked(move |builder, phase| shared.borrow_mut().run_in(builder, phase))
        } else {
            wrapped
        };
        wrapped.with_rank(at.rank)
    }));
    // Stable: at one place, the translated ones first.
    merged.sort_by_key(Splice::at);
    merged
}
