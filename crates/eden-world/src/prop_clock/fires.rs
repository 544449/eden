//! The meshes of the map that give light at night (`crate::day_lights`): a
//! camp fire's flames, a portal's glow. They are parts of its props, and of
//! the scenery it scatters, of which only fire counts: the other glowing
//! things there are its rain and splashes. The parts that glow are
//! [`super::glows`]'.
//!
//! Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT):
//! `CurrentFlame`, for a mesh.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::SceneTexture;
use eden_client::day_night::lights::{Burner, DrawKind, FlameDraw, FlameSource, Origin};
use eden_client::map_content::foliage::draw::GROUND_MIP;
use eden_client::map_content::geometry::{MapProps, PartDrawState, PropPartRef};
use eden_client::part_stages::PartStages;
use eden_math::v3::{length, sub};
use eden_render::{PartId, Scene};

use super::PropClock;
use crate::day_lights::{Shown, flame_of};
use crate::map_load::content::MapContent;

/// A mesh that gives light while it is drawn.
#[derive(Debug)]
pub(super) struct Burning {
    draw: FlameDraw,
    place: Place,
}

#[derive(Debug, Clone, Copy)]
enum Place {
    /// A prop's part that stands still.
    Still(PartId, FlameSource),
    /// A posed prop's part: the instance, and which of its parts.
    Posed(PartId, usize, usize),
    /// Scattered scenery, which nothing switches off.
    Scattered(FlameSource),
}

/// Mesh `part` as the lights see it; `None`: it never gives light.
pub(super) fn mesh(
    (desc, .., base, alpha_test): PropPartRef<'_>,
    (program, state): (Option<&PartStages>, Option<PartDrawState>),
    textures: &[SceneTexture],
) -> Option<FlameDraw> {
    let kind = DrawKind::of_mesh(&desc, state?, alpha_test.is_some());
    let draw = flame_of((program, base), kind, textures).filter(FlameDraw::mesh_gives_light)?;
    let triangles = usize::try_from(desc.index_count).ok()?.checked_div(3)?;
    Some(FlameDraw { triangles, ..draw })
}

/// Prop `prop` of the map, of `model`.
fn prop_words(model: u32, prop: usize) -> String {
    format!("model {model} (0x{model:X}), prop {prop}")
}

impl PropClock {
    /// Shows `lights` the burning meshes of the map that are drawn.
    pub fn show_fires(&mut self, scene: &Scene, content: &MapContent, lights: Option<&mut Shown>) {
        let Some(lights) = lights else {
            return;
        };
        let (burning, glowing) = self.burning.take().unwrap_or_else(|| {
            let glowing = self.glowing_parts(&content.props, content.lighting.mod2x);
            let burning = self.burning_meshes(content);
            tracing::debug!(
                burning = burning.len(),
                glowing = glowing.len(),
                "meshes that give light"
            );
            (burning, glowing)
        });
        self.show_glows(scene, &glowing, lights);
        for Burning { draw, place } in &burning {
            let (id, source) = match *place {
                Place::Scattered(source) => (None, source),
                Place::Still(id, source) => (Some(id), source),
                Place::Posed(id, instance, part) => {
                    match self.animation.part_pose(instance, part) {
                        // Without a palette it was never posed yet.
                        Some((palette, (low, high))) if !palette.is_empty() => {
                            let burner = Burner::Part(instance, part);
                            (Some(id), FlameSource::mesh(low, high).of(burner))
                        }
                        _ => continue,
                    }
                }
            };
            if !lights.reaches(&source) {
                continue;
            }
            let Some(id) = id else {
                lights.see_mesh(*draw, source);
                continue;
            };
            if scene.is_hidden(id) != Some(false) {
                lights.hide_mesh(*draw, source);
                continue;
            }
            let mut draw = *draw;
            // A portal's glow comes and goes with its colour.
            if let Some((Some(material), _)) = scene.textured_state(id) {
                let [_, _, _, alpha] = material.tfactor;
                draw.factor_alpha = alpha;
            }
            lights.see_mesh(draw, source);
        }
        self.burning = Some((burning, glowing));
    }

    /// What of the map gives the light `origin` at `position`, for a report.
    /// What stands still is known by its place: the nearest mesh that burns
    /// there.
    pub fn light_source(&self, props: &MapProps, origin: Origin, position: [f32; 3]) -> String {
        /// As far as sightings of one flame are apart, and some more.
        const SAME_PLACE: f32 = 120.0;
        let still = |id: PartId| {
            let origin = props.part_origin(self.parts.iter().position(|&part| part == id)?)?;
            Some(prop_words(origin.model_id, origin.instance))
        };
        let posed = |(instance, part): (usize, usize)| {
            let (parts, _) = self.animation.instance_parts(instance)?;
            let origin = props.part_origin(parts.start.checked_add(part)?)?;
            let prop = self.animation.prop_index(instance)?;
            Some(prop_words(origin.model_id, prop))
        };
        let known = self.burning.as_ref();
        let words = match origin {
            Origin::Burner(Burner::Part(instance, part)) => posed((instance, part)),
            Origin::Burner(Burner::Cloud(instance, cloud)) => {
                self.effects
                    .placed_as(instance)
                    .map(|(model, prop, scattered)| {
                        let of = if scattered {
                            format!("model {model} (0x{model:X}), scattered scenery {prop}")
                        } else {
                            prop_words(model, prop)
                        };
                        format!("{of}, particle cloud {cloud}")
                    })
            }
            Origin::Glow(key) => known.and_then(|(_, glowing)| {
                let (id, instance) = glowing.get(usize::try_from(key).ok()?)?.drawn();
                instance.map_or_else(|| still(id), posed)
            }),
            _ => known.and_then(|(burning, _)| {
                let places = burning.iter().filter_map(|burning| {
                    let (id, source) = match burning.place {
                        Place::Still(id, source) => (Some(id), source),
                        Place::Scattered(source) => (None, source),
                        Place::Posed(..) => return None,
                    };
                    Some((length(sub(source.place(&burning.draw), position)), id))
                });
                let near = places.filter(|&(apart, _)| apart <= SAME_PLACE);
                let (_, id) = near.min_by(|(a, _), (b, _)| a.total_cmp(b))?;
                id.map_or_else(|| Some("scattered scenery".to_owned()), still)
            }),
        };
        words.unwrap_or_else(|| "model not known".to_owned())
    }

    /// The parts of the props that are drawn as templates.
    pub(super) fn posed_templates(&self) -> BTreeSet<usize> {
        self.templates.iter().flatten().copied().collect()
    }

    /// The parts of the posed props: what is drawn, its template, and the
    /// instance with which of its parts.
    pub(super) fn posed_parts(&self) -> impl Iterator<Item = (PartId, usize, (usize, usize))> {
        let instances = self.ids.iter().zip(&self.templates).enumerate();
        instances.flat_map(|(at, (ids, templates))| {
            let first = self.animation.instance_parts(at).map(|(range, _)| range);
            let parts = ids.iter().zip(templates);
            parts.filter_map(move |(&id, &template)| {
                let part = template.checked_sub(first.as_ref()?.start)?;
                Some((id, template, (at, part)))
            })
        })
    }

    /// The meshes of the map that give light.
    fn burning_meshes(&self, content: &MapContent) -> Vec<Burning> {
        let (props, foliage) = (&content.props, &content.foliage);
        let mod2x = content.lighting.mod2x;
        let draws: Vec<Option<FlameDraw>> = (0..props.len())
            .map(|i| {
                let program = props.part_stages(i, mod2x).and_then(Result::ok);
                mesh(
                    props.part(i)?,
                    (program, props.part_state(i)),
                    props.textures(),
                )
            })
            .collect();
        let posed = self.posed_templates();
        let mut out = Vec::new();
        for (i, (draw, &id)) in draws.iter().zip(&self.parts).enumerate() {
            if let (Some(draw), Some((_, _, _, low, high, ..)), false) =
                (*draw, props.part(i), posed.contains(&i))
            {
                let place = Place::Still(id, FlameSource::mesh(low, high));
                out.push(Burning { draw, place });
            }
        }
        for (id, template, (instance, part)) in self.posed_parts() {
            if let Some(&Some(draw)) = draws.get(template) {
                let place = Place::Posed(id, instance, part);
                out.push(Burning { draw, place });
            }
        }
        // Many placements share a template: each is looked at once.
        let mut fires: BTreeMap<usize, Option<FlameDraw>> = BTreeMap::new();
        for i in 0..foliage.len() {
            // The source leaves the ground cover out.
            if foliage.part_mip(i) == Some(GROUND_MIP) {
                continue;
            }
            let (Some(template), Some(part)) = (foliage.part_template(i), foliage.part(i)) else {
                continue;
            };
            let (_, _, _, low, high, ..) = part;
            let draw = *fires.entry(template).or_insert_with(|| {
                let program = foliage.part_stages(i, mod2x).and_then(Result::ok);
                mesh(part, (program, foliage.part_state(i)), foliage.textures())
                    .filter(FlameDraw::is_fire)
            });
            if let Some(draw) = draw {
                let place = Place::Scattered(FlameSource::mesh(low, high));
                out.push(Burning { draw, place });
            }
        }
        out
    }
}
