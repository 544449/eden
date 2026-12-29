//! The glowing meshes of the characters and of their spells, for the lights
//! of the night (`crate::day_lights`): parts that add to the picture. Those of
//! a character, of a gadget and of the items linked to one give a light each;
//! an effect's (a ghost's) give one together, in the colour they have now.
//!
//! OURS: also those of a character's clothes, a pair of gloves say, which the
//! source passes over: they have no texture of their own but a place on the
//! one put together for the character, dye and all.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT):
//! `CaptureAgentPose`, `CollectGlows` and `CurrentEffectPart`.

use std::collections::BTreeMap;

use eden_client::agent_model::AgentModel;
use eden_client::agent_model::part_bound::{RestBound, Sphere, rest_area, rest_texels};
use eden_client::day_night::lights::{
    Bearer, DrawKind, EffectPart, Emission, FactorUse, Glow, REACH_CURVE, TextureSample,
    carried_share,
};
use eden_client::dx9s_material::Dx9sTechnique;
use eden_client::props::animation::PaletteRows;
use eden_core::ids::IdMap;
use eden_render::Scene;
use eden_render::agent::AgentLayer;

use super::fires::{is_own, key};
use super::{Live, link_of};
use crate::day_lights::{Shown, emission_of};

/// A model's part that adds to the picture.
#[derive(Debug)]
pub(super) struct GlowPart {
    /// Which of the model's parts.
    index: usize,
    /// Its bound at rest.
    rest: RestBound,
    look: Look,
}

/// How large a worn glow counts as: its light reaches four times this far,
/// over the wearer to whoever stands beside.
const WORN_SIZE: f32 = 50.0;
/// What is worn and gives less than this is a sheen on cloth or metal, or
/// gloves dyed black, and no light.
const WORN_LEAST: f32 = 0.1;

/// How a [`GlowPart`] shines.
#[derive(Clone, Copy, Debug)]
struct Look {
    kind: DrawKind,
    emission: Emission,
    /// The area of its mesh.
    area: f32,
    /// The area of the disc of its radius at rest.
    disc: f32,
    /// How it takes its moving colour; `None`: an effect gives no light by it.
    factor: Option<FactorUse>,
    /// It is clothing, with a place on the character's own texture.
    worn: bool,
}

/// Where the glowing parts of a drawn agent are.
#[derive(Debug)]
pub(super) struct Placed {
    /// The agent's model.
    model: usize,
    /// By the model's [`GlowPart`]s.
    spheres: Vec<Option<Sphere>>,
}

/// The glowing parts of `model`. `mod2x`: the map's.
fn glows_of(model: &AgentModel, mod2x: bool) -> Vec<GlowPart> {
    let mut dark = Vec::new();
    let part = |index| {
        let (desc, .., slot, base, alpha_test) = model.part(index)?;
        let kind = DrawKind::of_mesh(&desc, model.part_state(index)?, alpha_test.is_some());
        if !kind.adds() {
            return None;
        }
        let program = model.part_stages(index, mod2x).and_then(Result::ok);
        let factor = program.and_then(|program| {
            let factor = FactorUse::of(program.stages.first()?)?;
            let shader = model.part_dx9s(index);
            let fades = shader.is_some_and(Dx9sTechnique::fades_by_model_colour);
            Some(if fades && program.tfactor_track.is_some() {
                factor.faded_by_program()
            } else {
                factor
            })
        });
        let rest = RestBound::of(model, index);
        let radius = rest.posed(&[REST]).map_or(0.0, |(_, radius)| radius);
        let of_file = emission_of((program, base), model.textures());
        let worn = of_file.is_none();
        let look = of_file
            .map(|emission| (emission, rest_area(model, index)))
            .or_else(|| worn_emission(model, index, slot))
            .map(|(emission, area)| Look {
                kind,
                emission,
                area,
                disc: std::f32::consts::PI * radius * radius,
                factor,
                worn,
            })
            .filter(|look| !worn || look.strength() >= WORN_LEAST);
        if look.is_none() {
            dark.push(index);
        }
        let look = look?;
        Some(GlowPart { index, rest, look })
    };
    let mut parts: Vec<GlowPart> = (0..model.len()).filter_map(part).collect();
    // One light a wearer: the claws of a glove, not the sheen over them.
    let worn = parts.iter().filter(|part| part.look.worn);
    let brightest = worn
        .max_by(|a, b| a.look.strength().total_cmp(&b.look.strength()))
        .map(|part| part.index);
    parts.retain(|part| !part.look.worn || Some(part.index) == brightest);
    if !dark.is_empty() {
        tracing::debug!(parts = ?dark, "these add to the picture and give no light");
    }
    parts
}

/// What part `index` of `model` gives off of the character's texture in
/// `slot`, and its area. It reads the texels, so once for each model.
fn worn_emission(model: &AgentModel, index: usize, slot: Option<usize>) -> Option<(Emission, f32)> {
    let mut atlases = model.atlases().iter();
    let atlas = atlases.find(|atlas| Some(atlas.slot()) == slot)?;
    let places = rest_texels(model, index);
    let width = usize::try_from(atlas.width()).ok()?;
    let emission = Emission::of_mesh(atlas.pixels(), width, &places)?;
    Some((emission, places.iter().map(|&(_, area)| area).sum()))
}

/// Whether an effect of `model` gives light by its meshes.
pub(super) fn effect_glows(model: &AgentModel, mod2x: bool) -> bool {
    let glows = glows_of(model, mod2x);
    glows.iter().any(|part| part.look.factor.is_some())
}

/// A model at rest.
const REST: PaletteRows = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

impl Look {
    /// How strong its light is as it is carried or worn, its moving colour
    /// white.
    fn strength(&self) -> f32 {
        let glow = self.carried(0, ([0.0; 3], 0.0), [u8::MAX; 4]);
        glow.sample.lit_strength
    }

    /// The part as the light `key` a character carries, `radius` large around
    /// `centre`: as bright as it glows, and reaching less far if it glows less.
    /// What is worn reaches as far however it glows ([`WORN_SIZE`]).
    ///
    /// OURS: the source goes by the texture's bright texels alone, so a small
    /// plate shines like a fire, never by the alpha, and never by the moving
    /// colour `tfactor`, so a glow that pulses gives a steady light.
    fn carried(&self, key: u64, (centre, radius): Sphere, tfactor: [u8; 4]) -> Glow {
        let tint = self.factor.map_or([1.0; 3], |factor| {
            factor.tint(self.kind, tfactor).map(|c| c.min(1.0))
        });
        let [r, g, b] = tint;
        // Where the alpha does not fade the part it may be a gloss mask.
        let sample = self.emission.sample(self.kind.fades_by_alpha());
        let bright = sample.mean.into_iter().fold(0.0, f32::max);
        let share = carried_share(self.area * bright);
        let [red, green, blue] = sample.mean;
        Glow {
            key,
            position: centre,
            size: if self.worn {
                WORN_SIZE
            } else {
                radius * share.powf(REACH_CURVE)
            },
            sample: TextureSample {
                mean: [red * r, green * g, blue * b],
                lit_strength: sample.lit_strength * share * r.max(g).max(b),
                ..sample
            },
            fixed: false,
            bearer: Bearer::Other,
            worn: self.worn,
        }
    }

    /// Shows `lights` part `part` of agent `id` at `sphere`, its colour now
    /// `tfactor`, for `bearer`.
    fn show(
        &self,
        lights: &mut Shown,
        (id, part): (u32, usize),
        (centre, radius): Sphere,
        tfactor: [u8; 4],
        bearer: Bearer,
    ) {
        if is_own(id) {
            let glow = self.carried(key(id, part), (centre, radius), tfactor);
            lights.see_glow(Glow { bearer, ..glow });
        } else if let Some(factor) = self.factor {
            let sample = self.emission.sample(self.kind.uses_alpha());
            let bright = sample.mean.into_iter().fold(0.0, f32::max);
            lights.see_effect(EffectPart {
                effect: u64::from(id),
                part,
                sample,
                tint: factor.tint(self.kind, tfactor),
                centre,
                radius,
                fill: if self.disc > 0.0 {
                    self.area * bright / self.disc
                } else {
                    0.0
                },
            });
        }
    }
}

impl Live {
    /// Keeps where the glowing parts of agent `id` are under the frame's
    /// `palettes`, while anything gives light.
    pub(super) fn place_glows(&mut self, id: u32, palettes: &[Vec<PaletteRows>]) {
        let Some(mod2x) = self.glow_mod2x else {
            return;
        };
        let Some((_, index)) = self.world.placement(id) else {
            return;
        };
        let Some(model) = self.world.model(index) else {
            return;
        };
        let parts = self
            .glowing
            .entry(index)
            .or_insert_with(|| glows_of(model, mod2x));
        if parts.is_empty() {
            return;
        }
        let spheres = parts
            .iter()
            .map(|part| part.rest.posed(palettes.get(part.index)?))
            .collect();
        let placed = Placed {
            model: index,
            spheres,
        };
        self.glow_places.insert(id, placed);
    }

    /// Shows `lights` the glowing parts that are drawn.
    pub(super) fn show_glows(&mut self, scene: &Scene, lights: &mut Shown) {
        let world = &self.world;
        let model_of = |id| world.placement(id).map(|(_, index)| index);
        let player = self.player_id();
        let gadget = |id| self.gadgets.iter().any(|&(gadget, _)| gadget == id);
        let bearer = |id| bearer_of(id, player, gadget(id));
        show_placed(
            (&mut self.glow_places, &self.glowing),
            model_of,
            bearer,
            (scene, &self.layer),
            lights,
        );
    }
}

/// Who carries or wears what glows of the drawn agent `id`: `player`, another
/// character, or nobody a `gadget`. A linked item is its agent's.
pub(super) fn bearer_of(id: u32, player: Option<u32>, gadget: bool) -> Bearer {
    let owner = link_of(id).map_or(id, |(agent, _)| agent);
    if gadget {
        Bearer::Nobody
    } else if Some(owner) == player {
        Bearer::Player
    } else {
        Bearer::Other
    }
}

/// Shows `lights` the parts among `glowing`, by model, that `layer` draws in
/// `scene` where `places` has them, by agent. `model_of`: an agent's model
/// now, `None` once it is gone; `bearer`: who has what glows of it, nobody a
/// gadget.
fn show_placed(
    (places, glowing): (&mut IdMap<Placed>, &BTreeMap<usize, Vec<GlowPart>>),
    model_of: impl Fn(u32) -> Option<usize>,
    bearer: impl Fn(u32) -> Bearer,
    (scene, layer): (&Scene, &AgentLayer),
    lights: &mut Shown,
) {
    // Those that are gone, or have another model by now.
    places.retain(|&id, placed| model_of(id) == Some(placed.model));
    for (&id, placed) in &*places {
        let Some(parts) = glowing.get(&placed.model) else {
            continue;
        };
        let ids = layer.part_ids(id);
        let bearer = bearer(id);
        for (part, sphere) in parts.iter().zip(&placed.spheres) {
            let (Some(sphere), Some(&drawn)) = (*sphere, ids.get(part.index)) else {
                continue;
            };
            if !lights.near(sphere.0) || scene.is_hidden(drawn) != Some(false) {
                continue;
            }
            // A translated part has no stages: an effect gives none by it.
            let Some((Some(material), _)) = scene.textured_state(drawn) else {
                if is_own(id) {
                    let on = (id, part.index);
                    part.look.show(lights, on, sphere, [u8::MAX; 4], bearer);
                }
                continue;
            };
            let on = (id, part.index);
            part.look.show(lights, on, sphere, material.tfactor, bearer);
        }
    }
}

#[cfg(test)]
mod survey;

#[cfg(test)]
mod tests {
    use super::super::{GHOST_ID_BASE, LINK_ID_BASE};
    use super::*;
    use crate::day_lights::lit_at_night;
    use eden_mapdraw::gpu_test::WHITE;

    use eden_mapdraw::gpu_test::small_map;

    use eden_assets::material::BlendFactor;
    use eden_client::day_night::lights::{GLOW_CURVE, PointLight, SHEEN_GLOW, Texels};
    use eden_client::part_stages::{
        PartArg, PartArgRef, PartChannel, PartStage, PartTexCoord, StageAddress,
    };
    use eden_mapdraw::gpu_test::triangle;
    use eden_render::Subject;
    use eden_render::agent::AgentPart;

    /// A part drawn additively, its texture white and its colour from the
    /// model's moving one.
    fn white() -> Look {
        let arg = |source| PartArgRef {
            source,
            complement: false,
        };
        let channel = PartChannel {
            d3d_op: 4,
            arg1: arg(PartArg::Texture),
            arg2: arg(PartArg::TFactor),
        };
        let stage = PartStage {
            colour: channel,
            alpha: channel,
            slot: Some(0),
            tex_coord: PartTexCoord::Uv(0),
            plate: false,
            blit: None,
            transform: None,
            matrix: false,
            address: StageAddress::WRAP,
        };
        Look {
            kind: DrawKind {
                blend: Some((BlendFactor::SrcAlpha, BlendFactor::One)),
                depth_write: false,
                alpha_test: false,
                bones: true,
            },
            emission: Emission::measure(Texels::Rgba(&[255; 256]), [8, 8]).expect("8 x 8"),
            area: SHEEN_GLOW,
            disc: SHEEN_GLOW,
            factor: FactorUse::of(&stage),
            worn: false,
        }
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const DARK: [u8; 4] = [255, 0, 0, 0];

    /// Whether `light` has the hue `want`.
    fn hued(light: &PointLight, want: [f32; 3]) -> bool {
        let mut pairs = light.colour.into_iter().zip(want);
        pairs.all(|(got, want)| (got - want).abs() < 1e-6)
    }

    fn at(x: f32) -> Sphere {
        ([x, 0.0, -50.0], 20.0)
    }

    /// An effect is one light in the colour its parts have now, and none once
    /// they have faded; two effects are two.
    ///
    /// Fails when every part is its own effect, or `tfactor` is not read.
    #[test]
    fn an_effect_is_one_light_in_its_colour_now() {
        let lights = lit_at_night(|shown| {
            white().show(shown, (GHOST_ID_BASE, 0), at(400.0), RED, Bearer::Other);
            white().show(shown, (GHOST_ID_BASE, 1), at(450.0), RED, Bearer::Other);
            white().show(shown, (GHOST_ID_BASE + 1, 0), at(900.0), RED, Bearer::Other);
            white().show(
                shown,
                (GHOST_ID_BASE + 2, 0),
                at(1_400.0),
                DARK,
                Bearer::Other,
            );
        });
        let mut places: Vec<f32> = lights.iter().map(|light| light.position[0]).collect();
        places.sort_by(f32::total_cmp);
        assert_eq!(places, [425.0, 900.0]);
        assert!(lights.iter().all(|light| hued(light, [1.0, 0.0, 0.0])));
    }

    /// The player's weapon, a frame of its own, is the player's.
    ///
    /// Fails when `link_of` is not asked.
    #[test]
    fn a_linked_weapon_is_its_agents() {
        let weapon = |agent| super::super::link_agent_id(agent, 1).expect("a link");
        let of = |id| bearer_of(id, Some(7), false);
        assert_eq!([7, weapon(7)].map(of), [Bearer::Player; 2]);
        assert_eq!([8, weapon(8)].map(of), [Bearer::Other; 2]);
        assert_eq!(bearer_of(weapon(7), None, false), Bearer::Other);
        assert_eq!(bearer_of(7, Some(7), true), Bearer::Nobody);
    }

    /// A spell's thin ring gives less light than a full disc of its size,
    /// also where its texture is dark for the most part.
    ///
    /// Fails when the fill is left at 1, or the texture's light is not in it.
    #[test]
    fn a_thin_ring_gives_less_light_than_a_disc() {
        let gain = |look: Look| {
            let on = (GHOST_ID_BASE, 0);
            let lights = lit_at_night(|shown| look.show(shown, on, at(400.0), RED, Bearer::Other));
            lights.first().map_or(0.0, |light| light.gain)
        };
        let whole = gain(white());
        assert!(whole > 0.0);
        let ring = Look {
            area: 0.05 * white().disc,
            ..white()
        };
        let share = gain(ring) / whole;
        assert!((share - 0.4387).abs() < 0.01, "{share}");
        // Grey texels count by half.
        let emission = Emission::measure(Texels::Rgba(&[128, 128, 128, 255].repeat(64)), [8, 8]);
        let grey = |fill: f32| Look {
            emission: emission.expect("8 x 8"),
            area: fill * white().disc,
            ..white()
        };
        let share = gain(grey(0.1)) / gain(grey(1.0));
        assert!((share - 0.4400).abs() < 0.01, "{share}");
    }

    /// A character's own glowing part and a weapon's shine each for itself, in
    /// the colour they have now, and not once that is dark.
    ///
    /// Fails when `is_own` is always false, or `tfactor` is not asked in
    /// [`Look::carried`].
    #[test]
    fn a_glowing_weapon_is_a_light_of_its_own() {
        let lights = lit_at_night(|shown| {
            white().show(shown, (1, 0), at(400.0), RED, Bearer::Other);
            white().show(shown, (LINK_ID_BASE, 0), at(900.0), RED, Bearer::Other);
            white().show(shown, (LINK_ID_BASE, 1), at(1_400.0), DARK, Bearer::Other);
        });
        assert_eq!(lights.len(), 2);
        for light in &lights {
            assert!(!light.fixed && light.wrap > 1.0, "carried: {light:?}");
            assert!(hued(light, [1.0, 0.0, 0.0]), "{light:?}");
        }
        assert!(lights.iter().all(|light| light.narrow), "{lights:?}");
        let gadget =
            lit_at_night(|shown| white().show(shown, (1, 0), at(400.0), RED, Bearer::Nobody));
        assert!(!gadget[0].narrow && gadget[0].gain > lights[0].gain);
        let half = white().carried(0, at(400.0), [255, 0, 0, 51]);
        assert!((half.sample.lit_strength - 0.2).abs() < 1e-6, "{half:?}");
    }

    /// **A SHEEN IS NO TORCH**: a plate that glows less gives less light, and
    /// reaches a little less far, by [`GLOW_CURVE`] and [`REACH_CURVE`]: an
    /// eighth of the light still reaches two thirds as far. What its alpha
    /// hides does not glow, unless the alpha does not fade it.
    ///
    /// Fails when the share is left at 1, a curve is straight, the reach goes
    /// by the share's root, or the alpha is never asked.
    #[test]
    fn a_small_or_faded_plate_gives_little_light() {
        let near = |got: f32, want: f32| assert!((got - want).abs() < 0.01, "{got}, not {want}");
        let of = |look: Look| {
            let glow = look.carried(0, at(400.0), [u8::MAX; 4]);
            (glow.sample.lit_strength, glow.size)
        };
        let whole = white();
        let (full, size) = of(whole);
        near(full, 1.0);
        near(size, 20.0);
        let big = Look {
            area: 5.0 * SHEEN_GLOW,
            ..whole
        };
        assert_eq!(of(big), (full, size), "no brighter than its texture");
        let (small, reach) = of(Look {
            area: 0.0625 * SHEEN_GLOW,
            ..whole
        });
        near(small, 0.125);
        near(reach, 13.195);

        // White, and seen a fifth.
        let texels: Vec<u8> = [255, 255, 255, 51].repeat(64);
        let emission = Emission::measure(Texels::Rgba(&texels), [8, 8]).expect("8 x 8");
        let faded = Look { emission, ..whole };
        near(of(faded).1, 15.71);
        let mut covers = faded;
        covers.kind.blend = Some((BlendFactor::One, BlendFactor::One));
        near(of(covers).0, 1.0);
        near(of(covers).1, 20.0);
    }

    /// Glowing gloves reach as far when they glow less, both under the limit
    /// a worn light has.
    ///
    /// Fails when the reach goes by the share.
    #[test]
    fn worn_gloves_have_one_reach() {
        let gloves = |area| Look {
            worn: true,
            area,
            ..white()
        };
        let light = |look: Look| {
            let lights =
                lit_at_night(|shown| look.show(shown, (1, 0), at(400.0), RED, Bearer::Other));
            let [light] = lights.as_slice() else {
                panic!("{lights:?}");
            };
            *light
        };
        let (whole, half) = (
            light(gloves(0.125 * SHEEN_GLOW)),
            light(gloves(0.0625 * SHEEN_GLOW)),
        );
        assert!(whole.narrow && hued(&whole, [1.0, 0.0, 0.0]), "{whole:?}");
        assert!((whole.radius - 200.0).abs() < 1e-3, "{whole:?}");
        assert!((half.radius - 200.0).abs() < 1e-3, "{half:?}");
        let share = half.gain / whole.gain;
        assert!((share - 0.5_f32.powf(GLOW_CURVE)).abs() < 1e-3, "{share}");
    }

    /// The glowing part of a character is a light while it is drawn. One that
    /// is gone, or is another model now, is forgotten.
    ///
    /// Fails when `is_hidden` is not looked at, or nothing is dropped from
    /// `places`.
    #[test]
    fn only_what_is_drawn_gives_light() {
        const MODEL: usize = 4;
        let Some(mut map) = small_map("a glowing character") else {
            return;
        };
        let scene = map.scene();
        let mut layer = AgentLayer::default();
        triangle(|geometry| {
            let part = AgentPart {
                geometry,
                appearance: WHITE,
            };
            let on = (Subject::Character, MODEL);
            layer.add_model(scene, on, [part]).map(drop)
        })
        .expect("a model");
        let mut places = IdMap::default();
        for (id, x) in [(1, 400.0), (2, 900.0)] {
            assert!(layer.spawn(scene, id, MODEL));
            let here = Placed {
                model: MODEL,
                spheres: vec![Some(at(x))],
            };
            places.insert(id, here);
        }
        assert!(scene.set_hidden(layer.part_ids(2)[0], true));
        let part = GlowPart {
            index: 0,
            rest: RestBound::default(),
            look: white(),
        };
        let glowing = BTreeMap::from([(MODEL, vec![part])]);
        let mut lit = |models: [Option<usize>; 2]| {
            let model_of = |id| if id == 1 { models[0] } else { models[1] };
            let lights = lit_at_night(|shown| {
                show_placed(
                    (&mut places, &glowing),
                    model_of,
                    |_| Bearer::Other,
                    (scene, &layer),
                    shown,
                );
            });
            let known: Vec<u32> = places.iter().map(|(&id, _)| id).collect();
            (lights.len(), known)
        };
        let here = Some(MODEL);
        assert_eq!(lit([here, here]), (1, vec![1, 2]), "2 is hidden");
        assert_eq!(lit([here, None]), (1, vec![1]), "2 is gone");
        assert_eq!(lit([Some(5), None]), (0, vec![]), "1 is another model");
    }
}
