//! Colours the server gives a prop: team paint, guild emblems and tints.

use std::collections::BTreeMap;

use eden_client::map_content::geometry::MapProps;
use eden_client::maps::mission_map::layers::colour_shift;

use super::PropClock;
use super::binding::{program_files, slots_by_blit};
use super::motion::REPORT_PLACEMENTS;

/// One part a prop's colour can reach ([`PropClock::colour_targets`]).
#[derive(Debug)]
struct ColourTarget {
    pub(super) id: eden_render::PartId,
    /// `(slot, file)` read through blit 2, then blit 1.
    by_blit: [Vec<(u8, u32)>; 2],
    /// `(texture, file)` its translated `DX9S` passes read through blit 2,
    /// then blit 1, where no stage does: a banner cloth's stage program is
    /// its fabric alone, and the dyed layer is the shader's second texture.
    by_program: [Vec<(eden_render::AtlasId, u32)>; 2],
}

/// What a prop's blit texture takes: the blit, the colour id, its shift and
/// a guild team's emblem with its key.
type BlitPaint<'a> = (
    u8,
    u8,
    Option<&'a eden_client::maps::mission_map::layers::ColourMatrix>,
    Option<(u32, &'a eden_client::tabard::EmblemImage)>,
);

/// A `272`'s paint: the team's colour id and, for a guild party, its emblem
/// (rendered into the blit-2 texture), keyed by the caller.
#[derive(Debug, Clone)]
pub struct TeamPaint {
    /// The party colour's id.
    pub colour: u8,
    /// The rendered emblem and its key.
    pub emblem: Option<(u32, std::sync::Arc<eden_client::tabard::EmblemImage>)>,
}

/// A prop colour's blits: 2, else 1 (the model's texture read).
pub(super) const BLIT_COLOUR_FIRST: u8 = 2;

/// See [`BLIT_COLOUR_FIRST`].
pub(super) const BLIT_COLOUR_THEN: u8 = 1;

/// `EDEN_PROP_COLOR=<tag>:<colour>[,…]` (**OURS**, the offline repro of
/// `271 PropColor`): applied at every bind, as the server's would be.
pub const PROP_COLOR_ENV: &str = "EDEN_PROP_COLOR";

/// [`PROP_COLOR_ENV`]'s pairs; a malformed one is reported and skipped.
pub(super) fn parse_prop_colours(text: &str) -> Vec<(u16, u8)> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .filter_map(|item| {
            let parsed = item.split_once(':').and_then(|(tag, colour)| {
                Some((tag.trim().parse().ok()?, colour.trim().parse().ok()?))
            });
            if parsed.is_none() {
                eden_base::report(&format_args!(
                    "{PROP_COLOR_ENV}: {item:?} is not <tag>:<colour>; skipped"
                ));
            }
            parsed
        })
        .collect()
}

impl ColourTarget {
    /// The `(slot, file)` pairs read through `blit` (2 or 1).
    fn slots(&self, blit: u8) -> &[(u8, u32)] {
        slots_by_blit(&self.by_blit, blit)
    }

    /// The `(texture, file)` pairs only its passes read through `blit`.
    pub(super) fn program(&self, blit: u8) -> &[(eden_render::AtlasId, u32)] {
        slots_by_blit(&self.by_program, blit)
    }

    /// Whether anything of it is read through `blit`.
    fn names(&self, blit: u8) -> bool {
        !self.slots(blit).is_empty() || !self.program(blit).is_empty()
    }
}

impl PropClock {
    /// `272 PropTeam {tag, team}`: the team is kept on the prop, and the prop's
    /// texture in blit 2, else blit 1, is reverted and then recoloured by the
    /// colour shift of the party colour of the team's first party. Team `0` reverts
    /// only. `paint` is the team's colour id and, for a guild party, its emblem:
    /// the guild's cape composite is rendered into a blit-2 texture; on blit 1, or
    /// with no tabard, the colour. `None`: team 0.
    pub fn server_team_paint(
        &mut self,
        tag: u16,
        paint: Option<&TeamPaint>,
        target: Option<(&MapProps, &mut eden_render::Scene)>,
    ) {
        match paint {
            Some(paint) => self.teams.insert(tag, paint.clone()),
            None => self.teams.remove(&tag),
        };
        let Some((props, scene)) = target else {
            return;
        };
        let colour = paint.map_or(0, |p| p.colour);
        let emblem = paint
            .and_then(|p| p.emblem.as_ref())
            .map(|(key, image)| (*key, image.as_ref()));
        let parts = self.recolour(tag, (colour, emblem), Some(props), scene);
        eden_base::report(&format_args!(
            "prop tag {tag}: team colour {colour}{}: {parts} parts {}",
            if emblem.is_some() {
                ", guild emblem"
            } else {
                ""
            },
            if paint.is_none() {
                "reverted"
            } else {
                "recoloured"
            }
        ));
    }

    /// `271 PropColor {tag, colour}`: non-zero → the prop takes the colour
    /// shift of `colour`, kept on the prop so its model replays it when the
    /// model is created; zero → the texture reverted on blits 1 and 2. Applied
    /// now when `target` (the map's props and scene) is given, else at the next
    /// [`PropClock::bind`].
    pub fn server_colour(
        &mut self,
        tag: u16,
        colour: u8,
        target: Option<(&MapProps, &mut eden_render::Scene)>,
    ) {
        if colour == 0 {
            self.colours.remove(&tag);
        } else {
            self.colours.insert(tag, colour);
        }
        let Some((props, scene)) = target else {
            return;
        };
        let parts = self.recolour(tag, (colour, None), Some(props), scene);
        let posed = self.animation.tagged().iter().any(|&(t, _)| t == tag);
        eden_base::report(&format_args!(
            "prop tag {tag}: colour {colour}: {parts} parts {}{}",
            if colour == 0 {
                "reverted"
            } else {
                "recoloured"
            },
            if posed {
                ""
            } else {
                " (no posed prop has this tag)"
            }
        ));
    }

    /// Recolours tag `tag`'s posed instance (a tagged prop is never baked,
    /// `map_content::geometry`): its texture in blit 2, else blit 1 (the model
    /// texture), reverted to the model's and then recoloured on the CPU
    /// ([`colour_shift`]). Every stage reading that blit draws the copy; a later
    /// pass or layer reading the same texture does too (Eden's own: they carry no
    /// blit id here). So do the translated `DX9S` passes
    /// (`Scene::swap_dx9s_texture`): the client recolours the texture itself, which
    /// every draw path samples. The prop's cloth pieces (`upload_cloth`, the same
    /// model's) take it too. Returns the parts recoloured (reverted, for colour 0).
    /// Without `props`, the cloth only (uploaded after the bind, `feed_effects`).
    /// With `emblem` (a guild team's `272`), a blit-2 texture takes the emblem image
    /// instead of the colour.
    #[allow(clippy::too_many_lines, reason = "one recolour pass, step by step")]
    pub(super) fn recolour(
        &mut self,
        tag: u16,
        (colour, emblem): (u8, Option<(u32, &eden_client::tabard::EmblemImage)>),
        props: Option<&MapProps>,
        scene: &mut eden_render::Scene,
    ) -> usize {
        let Some(at) = self
            .animation
            .tagged()
            .into_iter()
            .find_map(|(t, at)| (t == tag).then_some(at))
        else {
            return 0;
        };
        let (targets, sources) = self.colour_targets(at, props);
        // The model's own texture back first.
        let mut reverted = 0_usize;
        for target in &targets {
            let id = target.id;
            if let Some((stages, later)) = self.recoloured.remove(&id) {
                let _live = scene.restage(id, stages, later.clone());
                if let Some(material) = stages.as_ref() {
                    self.uv.retexture(id, material, &later);
                }
                reverted = reverted.saturating_add(1);
            }
            // The translated passes back on the model's texture.
            let mut passes = 0_usize;
            for (model, copy) in self.dx9s_swaps.remove(&id).unwrap_or_default() {
                passes = passes.saturating_add(scene.swap_dx9s_texture(id, (copy, model)));
            }
            // A part whose passes alone took the colour.
            if passes > 0 && target.by_blit.iter().all(Vec::is_empty) {
                reverted = reverted.saturating_add(1);
            }
        }
        let shift = colour_shift(colour);
        if shift.is_none() && emblem.is_none() {
            return reverted;
        }
        let Some(blit) = [BLIT_COLOUR_FIRST, BLIT_COLOUR_THEN]
            .into_iter()
            .find(|&blit| targets.iter().any(|t| t.names(blit)))
        else {
            if props.is_some() {
                eden_base::report(&format_args!(
                    "prop tag {tag}: no stage of its {} parts names blit 2 or 1",
                    targets.len()
                ));
            }
            return 0;
        };
        let mut recoloured = 0_usize;
        for target in &targets {
            let id = target.id;
            let mut swaps = Vec::new();
            for &(from, file) in target.program(blit) {
                let Some(texture) = sources.get(&file) else {
                    continue;
                };
                let paint = (blit, colour, shift.as_ref(), emblem);
                if let Some(tint) = self.blit_paint(scene, texture, paint)
                    && from != tint
                    && scene.swap_dx9s_texture(id, (from, tint)) > 0
                {
                    swaps.push((from, tint));
                }
            }
            let slots = target.slots(blit);
            if slots.is_empty() {
                if !swaps.is_empty() {
                    self.dx9s_swaps.insert(id, swaps);
                    recoloured = recoloured.saturating_add(1);
                }
                continue;
            }
            let Some((Some(mut material), mut later)) = scene.textured_state(id) else {
                continue;
            };
            let original = (Some(material), later.clone());
            let mut changed = !swaps.is_empty();
            for &(slot, file) in slots {
                let at = usize::from(slot);
                let (Some(&from), Some(texture)) = (material.textures.get(at), sources.get(&file))
                else {
                    continue;
                };
                let paint = (blit, colour, shift.as_ref(), emblem);
                let Some(tint) = self.blit_paint(scene, texture, paint) else {
                    continue;
                };
                let swap = |texture: &mut Option<eden_render::AtlasId>| {
                    if from.is_some() && *texture == from {
                        *texture = Some(tint);
                    }
                };
                if let Some(texture) = material.textures.get_mut(at) {
                    *texture = Some(tint);
                }
                for pass in &mut later {
                    pass.stages.textures.iter_mut().for_each(swap);
                }
                // The translated passes sample the copy too.
                if let Some(model) = from
                    && model != tint
                    && scene.swap_dx9s_texture(id, (model, tint)) > 0
                {
                    swaps.push((model, tint));
                }
                changed = true;
            }
            if changed {
                let _live = scene.restage(id, Some(material), later.clone());
                self.uv.retexture(id, &material, &later);
                self.recoloured.insert(id, original);
                if !swaps.is_empty() {
                    self.dx9s_swaps.insert(id, swaps);
                }
                recoloured = recoloured.saturating_add(1);
            }
        }
        recoloured
    }

    /// The picture `texture`, read through `blit`, is replaced by: a guild
    /// team's emblem on blit 2, else its copy in the colour.
    fn blit_paint(
        &mut self,
        scene: &mut eden_render::Scene,
        texture: &eden_client::SceneTexture,
        (blit, colour, shift, emblem): BlitPaint<'_>,
    ) -> Option<eden_render::AtlasId> {
        match (emblem, shift) {
            (Some((key, image)), _) if blit == BLIT_COLOUR_FIRST => {
                self.emblem_atlas(scene, key, image)
            }
            (_, Some(shift)) => self.tint(scene, texture, (colour, shift)),
            (_, None) => None,
        }
    }

    /// Posed instance `at`'s scene parts and its cloth pieces, each with the
    /// `(slot, file)` its stages read through blits 2 and 1, and those
    /// files' textures. The slots are the plain variant's. Assumed: the mod2x
    /// promotion changes ops, not the textures' slots
    /// (`part_stages::lower_pass`). A cloth piece also names what only its
    /// translated passes read through them ([`ColourTarget::by_program`]).
    fn colour_targets(
        &self,
        at: usize,
        props: Option<&MapProps>,
    ) -> (Vec<ColourTarget>, BTreeMap<u32, eden_client::SceneTexture>) {
        let mut targets = Vec::new();
        let mut sources = BTreeMap::new();
        let mut take = |id,
                        stages: Option<&eden_client::part_stages::PartStages>,
                        technique: Option<&eden_client::dx9s_material::Dx9sTechnique>,
                        textures: &[eden_client::SceneTexture]| {
            let mut source = |file| {
                if let Some(texture) = textures.iter().find(|t| t.file_id() == file) {
                    sources.entry(file).or_insert_with(|| texture.clone());
                }
            };
            let by_blit = [BLIT_COLOUR_FIRST, BLIT_COLOUR_THEN].map(|blit| {
                let mut slots: Vec<(u8, u32)> = Vec::new();
                if let Some(stages) = stages {
                    slots.extend(stages.blit_slots(blit).filter_map(|slot| {
                        let file = (*stages.textures.get(usize::from(slot))?)?;
                        source(file);
                        Some((slot, file))
                    }));
                }
                slots
            });
            let by_program = [BLIT_COLOUR_FIRST, BLIT_COLOUR_THEN].map(|blit| {
                let Some(technique) = technique else {
                    return Vec::new();
                };
                let layers = (technique.textures.as_slice(), technique.blits.as_slice());
                program_files(layers, blit, slots_by_blit(&by_blit, blit))
                    .into_iter()
                    .filter_map(|file| {
                        source(file);
                        Some((*self.effect_textures.get(&file)?, file))
                    })
                    .collect()
            });
            targets.push(ColourTarget {
                id,
                by_blit,
                by_program,
            });
        };
        if let (Some(props), Some(ids), Some(templates)) =
            (props, self.ids.get(at), self.templates.get(at))
        {
            for (&id, &template) in ids.iter().zip(templates) {
                if let Some(Ok(stages)) = props.part_stages(template, false) {
                    take(id, Some(stages), None, props.textures());
                }
            }
        }
        let Some(prop) = self.animation.prop_index(at) else {
            return (targets, sources);
        };
        for (instance, m) in self.effects.instances_of_prop(prop) {
            let (Some(model), Ok(agent)) = (self.effects.model(m), u32::try_from(instance)) else {
                continue;
            };
            // The layer's templates are the model's cloth pieces in order
            // (`upload_cloth`).
            for ((_, id), &(piece, _)) in self.cloth.parts_of(agent).into_iter().zip(model.cloths())
            {
                let stages = model.part_stages(piece, false).and_then(Result::ok);
                let technique = model.part_dx9s(piece);
                if stages.is_some() || technique.is_some() {
                    take(id, stages, technique, model.textures());
                }
            }
        }
        (targets, sources)
    }

    /// Emblem `key`'s image uploaded once per map.
    fn emblem_atlas(
        &mut self,
        scene: &mut eden_render::Scene,
        key: u32,
        image: &eden_client::tabard::EmblemImage,
    ) -> Option<eden_render::AtlasId> {
        // A cached emblem is reused only while the scene still holds it: the
        // last map's props took their atlases with them when they were cleared.
        if let Some(&atlas) = self.emblems.get(&key)
            && scene.has_atlas(atlas)
        {
            return Some(atlas);
        }
        match scene.queue_atlas(image.width, image.height, &image.pixels) {
            Ok(atlas) => {
                self.emblems.insert(key, atlas);
                Some(atlas)
            }
            Err(error) => {
                eden_base::report(&format_args!(
                    "prop team emblem {key:#x} would not upload: {error}"
                ));
                None
            }
        }
    }

    /// Texture `file` recoloured by `shift` (colour id `colour`): one copy
    /// per `(file, colour)` per map, as the client's per-instance copies
    /// are each recoloured alike.
    fn tint(
        &mut self,
        scene: &mut eden_render::Scene,
        texture: &eden_client::SceneTexture,
        (colour, shift): (u8, &eden_client::maps::mission_map::layers::ColourMatrix),
    ) -> Option<eden_render::AtlasId> {
        let file = texture.file_id();
        // `colour_shift` reads ids past 7 as 7: one copy for all of them.
        let colour = colour.min(eden_client::maps::mission_map::layers::LAST_COLOUR);
        // As the emblems: a copy the last map's clear released is made again.
        if let Some(&atlas) = self.tints.get(&(file, colour))
            && scene.has_atlas(atlas)
        {
            return Some(atlas);
        }
        let mut rgba = texture.pixels().to_vec();
        eden_client::maps::mission_map::layers::adjust_colours(&mut rgba, shift);
        match scene.queue_atlas(texture.width(), texture.height(), &rgba) {
            Ok(atlas) => {
                self.tints.insert((file, colour), atlas);
                Some(atlas)
            }
            Err(error) => {
                eden_base::report(&format_args!(
                    "prop colour: texture {file} would not upload: {error}"
                ));
                None
            }
        }
    }

    /// One line at a bind: the tagged props whose model names a colour blit
    /// (`271`'s targets).
    pub(super) fn report_colour_slots(&self, props: &MapProps) {
        let coloured: Vec<(u16, u8)> = self
            .animation
            .tagged()
            .into_iter()
            .filter_map(|(tag, at)| {
                let (targets, _) = self.colour_targets(at, Some(props));
                [BLIT_COLOUR_FIRST, BLIT_COLOUR_THEN]
                    .into_iter()
                    .find(|&blit| targets.iter().any(|t| t.names(blit)))
                    .map(|blit| (tag, blit))
            })
            .collect();
        if !coloured.is_empty() {
            eden_base::report(&format_args!(
                "props a 271 PropColor can recolour: {} tagged; first (tag, blit): {:?}",
                coloured.len(),
                coloured.iter().take(REPORT_PLACEMENTS).collect::<Vec<_>>()
            ));
        }
    }
}
