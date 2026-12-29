//! The map's props bound to the clock: programs, batches, slots.

use std::collections::BTreeMap;

use eden_client::agent_model::clouds::{CloudLook, ModelCloud};
use eden_client::agent_model::part_bound::RestBound;
use eden_client::map_content::geometry::MapProps;
use eden_client::part_stages::{PartArg, PartArgRef, PartChannel, PartStages};
use eden_client::props::animation::PropAnimation;

use super::PropClock;
use super::motion::REPORT_PLACEMENTS;
use super::occlusion::{FolOcc, occ_posed, occ_props};
use super::recolour::{BLIT_COLOUR_FIRST, PROP_COLOR_ENV, parse_prop_colours};
use crate::day_lights::CloudFlame;

/// Whether this run has no server to set the props' state: any `EDEN_FLOW`
/// but `live` (the map viewer, the headless shot, the mock flow).
pub(super) fn offline_flow() -> bool {
    !matches!(
        eden_base::flow_mode::requested(
            std::env::var_os(eden_base::flow_mode::FLOW_ENV).as_deref()
        ),
        Some(Ok(eden_base::flow_mode::FlowMode::Live))
    )
}

/// The bound at rest of each template (by `props`' part) of `animation` in a
/// band drawn back to front; its instances are ordered by it where they stand.
fn sorted_bounds(props: &MapProps, animation: &PropAnimation) -> BTreeMap<usize, RestBound> {
    (0..animation.instance_count())
        .filter_map(|i| animation.instance_parts(i))
        .filter(|&(_, first)| first)
        .flat_map(|(templates, _)| templates)
        .filter(|&i| {
            props
                .part_state(i)
                .is_some_and(|state| state.back_to_front())
        })
        .filter_map(|i| {
            let (desc, vertices, ..) = props.part(i)?;
            Some((i, RestBound::of_block(desc, vertices)))
        })
        .collect()
}

/// The files a `DX9S` technique's layers read through `blit`, each once,
/// less those in `staged` (its stage program's, recoloured with it).
pub(super) fn program_files(
    (textures, blits): (&[Option<u32>], &[Option<u8>]),
    blit: u8,
    staged: &[(u8, u32)],
) -> Vec<u32> {
    let mut files = Vec::new();
    for (texture, named) in textures.iter().zip(blits) {
        if let Some(file) = *texture
            && *named == Some(blit)
            && !staged.iter().any(|&(_, f)| f == file)
            && !files.contains(&file)
        {
            files.push(file);
        }
    }
    files
}

/// The slots `blit` colours: blit 2's list first, blit 1's second.
pub(super) fn slots_by_blit<T>(by_blit: &[Vec<(T, u32)>; 2], blit: u8) -> &[(T, u32)] {
    let at = usize::from(blit != BLIT_COLOUR_FIRST);
    by_blit.get(at).map_or(&[], Vec::as_slice)
}

/// A part's textured draw state (`Scene::textured_state`).
pub(super) type Textured = (
    Option<eden_render::StageMaterial>,
    Vec<eden_render::LaterPass>,
);

/// The effects' stage mapper (no `Debug` of its own).
pub(super) struct EffectStages(pub(super) eden_mapdraw::stage_map::StageMapper);

/// One effect model's batch per cloud and per lightning (model order) with
/// no sprites or triangles yet: the material, blend and band
/// [`PropClock::feed_effects`] copies per emitter per frame; `None` where
/// the material does not resolve (resolving it per emitter per frame
/// was a quarter of the feed at map 287493's 1146 batches).
#[derive(Debug, Default)]
pub(super) struct ModelBatches {
    pub(super) clouds: Vec<Option<eden_render::scene::particles::ParticleBatch>>,
    /// Per cloud: its material carries `0x2000`, so its sprites' colours are
    /// halved (`CloudLook::halves_colour`).
    pub(super) halved: Vec<bool>,
    /// Per cloud of things, smoke or snow ([`by_night`]): its material at night,
    /// and how much of the night it takes.
    pub(super) things: Vec<Option<(eden_render::StageMaterial, f32)>>,
    pub(super) lightnings: Vec<Option<eden_render::scene::particles::ParticleBatch>>,
    /// Per cloud, `crate::day_lights::flames_of`; `None` until the first
    /// frame in which fires give light.
    pub(super) flames: Option<Vec<Option<CloudFlame>>>,
}

/// Per cloud of `model`, the program its particles are drawn by at night: the
/// texture times the texture factor, and the share of the night's darkness they
/// take. `None` where they stay as they are.
///
/// The daylight is painted into the texture of falling leaves, stones, steam
/// and the like, and their program leaves the particle's colour out, so they
/// would glow in the dark. Three kinds are darkened:
/// - A thing, whose picture is cut out. In a model of which something adds to
///   what is behind it, it is a fire's or a spell's and stays.
/// - Smoke, whose picture is soft and covers what is behind it. A flame's glow
///   and smoke with fire in it give light (`crate::day_lights::flames_of`) and
///   stay.
/// - Snow, small pale sprites as soft as smoke, by half: at the whole it would
///   be lost before a dark slope. Glints, drops and insects, whose pictures are
///   nearly empty or dark, stay.
pub(super) fn by_night(
    model: &eden_client::agent_model::AgentModel,
    mod2x: bool,
) -> Vec<Option<(PartStages, f32)>> {
    use eden_render::BlendFactor::{InvSrcAlpha, InvSrcColour, One, SrcAlpha};
    /// `D3DTOP_SELECTARG1`, `D3DTOP_MODULATE`.
    const FIRST: u32 = 2;
    const PRODUCT: u32 = 4;
    /// The side of the smallest smoke. Flakes, drops and most glints are at
    /// most 15, nearly all smoke is 45 and up.
    const SMOKE: f32 = 40.0;
    /// The mean light of the darkest snow's picture; that of glints, drops,
    /// insects and dust is under .1.
    const SNOW: f32 = 0.12;
    let clouds = model.clouds();
    let blend = |look: &CloudLook| eden_mapdraw::part_draw::part_blend(look.state);
    let adds = clouds
        .iter()
        .any(|c| blend(&c.look).is_some_and(|b| matches!(b.dst, One | InvSrcColour)));
    let program = |(cloud, flame): (&ModelCloud, Option<CloudFlame>)| {
        let look = &cloud.look;
        let mut program = look.stages.get(mod2x).ok()?.clone();
        let [stage] = program.stages.as_mut_slice() else {
            return None;
        };
        let file = (*program.textures.get(usize::from(stage.slot?))?)?;
        let PartChannel { d3d_op, arg1, .. } = stage.colour;
        if (d3d_op, arg1.source) != (FIRST, PartArg::Texture) {
            return None;
        }
        let texture = model.textures().iter().find(|t| t.file_id() == file)?;
        let pale = || {
            let light = eden_client::day_night::lights::Emission::of(texture);
            light.is_some_and(|l| l.sample(true).mean.into_iter().fold(0.0, f32::max) >= SNOW)
        };
        stage.colour = PartChannel {
            d3d_op: PRODUCT,
            arg1,
            arg2: PartArgRef {
                source: PartArg::TFactor,
                complement: false,
            },
        };
        let share = if !texture.see_through() {
            if adds { 0.0 } else { 1.0 }
        } else if flame.is_some()
            || blend(look).is_none_or(|b| (b.src, b.dst) != (SrcAlpha, InvSrcAlpha))
        {
            0.0
        } else if cloud.largest_sprite() >= SMOKE {
            1.0
        } else if pale() {
            0.5
        } else {
            0.0
        };
        (share > 0.0).then_some((program, share))
    };
    let flames = crate::day_lights::flames_of(model, mod2x);
    clouds.iter().zip(flames).map(program).collect()
}

/// `thing` ([`by_night`]) without the share `dim` of its colour, as
/// `eden_mapdraw::particle_draw::dim_sprites` darkens smoke; `None` without one: it is
/// drawn by its own material.
pub(super) fn dimmed(
    thing: &eden_render::StageMaterial,
    dim: f32,
) -> Option<eden_render::StageMaterial> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a byte times a share of at most 1"
    )]
    let left = (255.0 * (1.0 - dim)).round() as u8;
    (dim > 0.0).then_some(eden_render::StageMaterial {
        tfactor: [left, left, left, 255],
        ..*thing
    })
}

impl ModelBatches {
    pub(super) fn new(
        model: &eden_client::agent_model::AgentModel,
        stages: &eden_mapdraw::stage_map::StageMapper,
        textures: &BTreeMap<u32, eden_render::AtlasId>,
    ) -> Self {
        let batch = |look: &eden_client::agent_model::clouds::CloudLook| {
            let program = look.stages.get(stages.mod2x());
            let material = stages.sprite_material(program, textures)?;
            Some(eden_render::scene::particles::ParticleBatch {
                material,
                clamp: eden_mapdraw::stage_map::slot_clamp(program),
                blend: eden_mapdraw::part_draw::part_blend(look.state),
                depth_write: look.state.depth_write,
                depth_test: true,
                alpha_test: eden_mapdraw::map_frame::cut_out(look.alpha_test),
                band: eden_render::DrawBand::new(look.state.band)
                    .unwrap_or(eden_render::DrawBand::OPAQUE),
                sprites: Vec::new(),
                triangles: Vec::new(),
                under: None,
            })
        };
        Self {
            clouds: model.clouds().iter().map(|c| batch(&c.look)).collect(),
            halved: model
                .clouds()
                .iter()
                .map(|c| c.look.halves_colour(stages.mod2x()))
                .collect(),
            things: by_night(model, stages.mod2x())
                .iter()
                .map(|thing| {
                    let (program, share) = thing.as_ref()?;
                    Some((stages.sprite_material(Ok(program), textures)?, *share))
                })
                .collect(),
            lightnings: model.lightnings().iter().map(|l| batch(&l.look)).collect(),
            flames: None,
        }
    }
}

impl PropClock {
    /// Replaces this clock with `props`' instances: gives each its scene
    /// part(s) and its first pose. A template's own part (from
    /// [`PropClock::loaded`]) is its model's first instance. `bin` gets each
    /// instance copy with its map prop index, for the horizon cull's cells
    /// (`map_view::vis`): the client bins every prop instance alike.
    #[allow(clippy::too_many_lines, reason = "one walk: parts, poses, tags")]
    pub fn bind(
        &mut self,
        props: &MapProps,
        scene: &mut eden_render::Scene,
        mut bin: impl FnMut(&mut eden_render::Scene, eden_render::PartId, usize),
    ) {
        let mut pending = std::mem::take(&mut self.pending);
        // A load that failed part-way left its ids at the front.
        let stale = pending.len().saturating_sub(props.len());
        let part_ids = pending.split_off(stale);
        let mut every = part_ids.clone();
        let animation = props.animation().clone();
        self.held = None;
        let mut uv = std::mem::take(&mut self.uv);
        let mut ids = Vec::with_capacity(animation.instance_count());
        let mut templates_of = Vec::with_capacity(animation.instance_count());
        let mut copies = 0_usize;
        let sorted = sorted_bounds(props, &animation);
        for instance in 0..animation.instance_count() {
            let mut parts = Vec::new();
            let mut part_templates = Vec::new();
            let Some((templates, first)) = animation.instance_parts(instance) else {
                ids.push(parts);
                templates_of.push(part_templates);
                continue;
            };
            for (k, template) in templates.enumerate() {
                let (Some(&source), Some((palette, (min, max)))) =
                    (part_ids.get(template), animation.part_pose(instance, k))
                else {
                    continue;
                };
                let id = if first {
                    uv.posed(source, instance);
                    Some(source)
                } else {
                    copies = copies.saturating_add(1);
                    let copy =
                        scene.load_instance(source, eden_render::Transform::IDENTITY, min, max);
                    if let (Some(copy), Some(prop)) = (copy, animation.prop_index(instance)) {
                        uv.copied(source, copy, (instance, prop), (min, max));
                        bin(scene, copy, prop);
                    }
                    every.extend(copy);
                    copy
                };
                if let Some(id) = id {
                    scene.set_posed(id, palette, min, max);
                    if let Some(rest) = sorted.get(&template) {
                        let _live = scene.set_sort_bound(id, rest.posed(palette));
                    }
                    // Its LODs measured from this instance's origin.
                    if let (Some((.., size)), Some(at)) = (
                        props.part_lods(template),
                        animation.instance_position(instance),
                    ) {
                        let _known = scene.set_lod_anchor(id, Some((at, size)));
                    }
                    parts.push(id);
                    part_templates.push(template);
                }
            }
            ids.push(parts);
            templates_of.push(part_templates);
        }
        let (moving, billboard) = animation.census();
        if !animation.is_empty() {
            eden_base::report(&format_args!(
                "props posed per frame: {} instances of {} models ({moving} moving, {billboard} \
                 billboard), {copies} instance draws sharing their model's upload",
                animation.instance_count(),
                animation.model_count(),
            ));
        }
        let lit_clouds = props
            .clouds_in_light()
            .iter()
            .map(|lit| {
                let parts = lit.parts.iter().filter_map(|&at| part_ids.get(at).copied());
                ((lit.instance, lit.cloud), parts.collect())
            })
            .collect();
        let effects = props.effects().clone();
        if !effects.is_empty() {
            let first: Vec<_> = effects.placements().take(REPORT_PLACEMENTS).collect();
            eden_base::report(&format_args!(
                "props with particle clouds, lightning or cloth: {} instances of {} models \
                 ({} with cloth); first (model, position): {first:?}",
                effects.placements().count(),
                effects.models().count(),
                effects.cloth_poses().len()
            ));
        }
        let server = std::mem::take(&mut self.server);
        let colours = std::mem::take(&mut self.colours);
        let teams = std::mem::take(&mut self.teams);
        let idle_switch = self.idle_switch;
        let mut occ = occ_props(props, &part_ids, &templates_of);
        occ.extend(occ_posed(props, &animation, (&ids, &templates_of)));
        let models: std::collections::BTreeSet<u32> = (0..props.len())
            .filter_map(|i| props.part_origin(i).map(|o| o.model_id))
            .filter_map(|m| props.occluder(m).map(|o| (m, o)))
            .filter(|(_, o)| o.never)
            .map(|(m, _)| m)
            .collect();
        let first: Vec<_> = occ
            .iter()
            .take(REPORT_PLACEMENTS)
            .map(|p| (p.centre, p.bounds.0[2], p.bounds.1[2]))
            .collect();
        eden_base::report(&format_args!(
            "props the occluder fade tests: {} instances ({} posed; {} parts; {} models never \
             fade, model_flags 0x40); first (centre, z range): {first:?}",
            occ.len(),
            occ.iter().filter(|p| p.posed.is_some()).count(),
            occ.iter().map(|p| p.parts.len()).sum::<usize>(),
            models.len()
        ));
        *self = Self {
            animation,
            ids,
            templates: templates_of,
            sorted,
            uv,
            effects,
            lit_clouds,
            parts: every,
            occ,
            idle_switch,
            ..Self::default()
        };
        // The props' ambient loops start with their models, before the first
        // frame's sounds (`PropEffects::start_ambient_sounds`).
        self.start_ambient();
        if !self.ambient.is_empty() {
            let first: Vec<_> = self
                .ambient
                .iter()
                .take(REPORT_PLACEMENTS)
                .map(|s| (s.prop_index, s.file, s.position, s.param))
                .collect();
            eden_base::report(&format_args!(
                "props: {} ambient sound loops started (flags {:#x}) on {} props; first (prop, \
                 file, position, radius): {first:?}",
                self.ambient.len(),
                eden_client::props::effects::AMBIENT_SOUND_FLAGS,
                self.ambient
                    .iter()
                    .map(|s| s.prop_index)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
            ));
        }
        let tagged = self.animation.tagged();
        if !tagged.is_empty() {
            let first: Vec<_> = tagged
                .iter()
                .take(REPORT_PLACEMENTS)
                .map(|&(tag, at)| {
                    let centre = self.animation.instance_bounds(at).map(|(lo, hi)| {
                        lo.iter()
                            .zip(hi)
                            .map(|(a, b)| (a + b) * 0.5)
                            .collect::<Vec<f32>>()
                    });
                    let ids: Vec<String> = self
                        .animation
                        .sequence_ids(at)
                        .iter()
                        .map(|id| format!("{id:#x}"))
                        .collect();
                    (tag, self.animation.model_id(at), centre, ids)
                })
                .collect();
            eden_base::report(&format_args!(
                "props tagged for the server's animations: {} posed; first (tag, model, centre, \
                 sequence ids): {first:?}",
                tagged.len()
            ));
        }
        for (tag, (sequence, flags)) in server {
            self.set_server_animation(tag, sequence, flags);
        }
        // With no server to set their state, the offline viewer's gadgets play
        // their idle (`eden_client::props::animation::GADGET_IDLE_ANIMATION`);
        // a live session's `270`s set it instead, as in the client.
        if offline_flow() && self.offline_idle() {
            let played = self.animation.play_idle();
            if played > 0 {
                eden_base::report(&format_args!(
                    "offline: {played} server-tagged props play their idle sequence \
                     (prop animation {})",
                    eden_client::props::animation::GADGET_IDLE_ANIMATION
                ));
            }
        }
        self.report_colour_slots(props);
        for (tag, colour) in colours {
            self.server_colour(tag, colour, Some((props, scene)));
        }
        if let Some(text) = std::env::var_os(PROP_COLOR_ENV) {
            for (tag, colour) in parse_prop_colours(&text.to_string_lossy()) {
                self.server_colour(tag, colour, Some((props, scene)));
            }
        }
        // A team wins over a colour (as in the client).
        for (tag, paint) in teams {
            self.server_team_paint(tag, Some(&paint), Some((props, scene)));
        }
    }

    /// Whether the offline viewer's server-tagged props play
    /// their idle: off until [`PropClock::set_offline_idle`].
    pub fn offline_idle(&self) -> bool {
        self.idle_switch.unwrap_or(false)
    }

    /// Replaces the foliage the occluder fade tests with
    /// `foliage`'s tested placements (`FoliageOccluder::tested`), grouped by
    /// placement from `placed`: each scene part `load_foliage_parts` loaded
    /// or placed, with its `MapFoliage::part` index (its `bin` callback's
    /// pairs). Call it after [`PropClock::bind`], which clears them.
    pub fn bind_foliage(
        &mut self,
        foliage: &eden_client::map_content::foliage::draw::MapFoliage,
        placed: &[(usize, eden_render::PartId)],
    ) {
        let mut by_placement: BTreeMap<usize, FolOcc> = BTreeMap::new();
        let mut untested = std::collections::BTreeSet::new();
        // The renderer's keep radius and band, the same `u16` clamp
        // (`load_foliage_parts`).
        let units = |v: u32| f32::from(u16::try_from(v).unwrap_or(u16::MAX));
        for &(index, id) in placed {
            let Some(occluder) = foliage.part_occluder(index) else {
                continue;
            };
            let (Some(origin), Some([x, y, _]), Some(end), Some(band), Some(part)) = (
                foliage.part_origin(index),
                foliage.part_transform(index),
                foliage.part_keep_radius(index).map(units),
                foliage.part_prop_fade(index).map(units),
                foliage.part(index),
            ) else {
                continue;
            };
            if !occluder.tested() {
                untested.insert(origin.instance);
                continue;
            }
            let (min, max) = (part.3, part.4);
            let prop = by_placement
                .entry(origin.instance)
                .or_insert_with(|| FolOcc {
                    centre: [x[3], y[3]],
                    occluder,
                    range: (end - band, end),
                    parts: Vec::new(),
                    bounds: (min, max),
                    fade: eden_client::props::occlusion::FadeState::default(),
                    drawn: 1.0,
                });
            prop.parts.push((index, id));
            let (lo, hi) = &mut prop.bounds;
            for ((l, h), (a, b)) in lo
                .iter_mut()
                .zip(hi.iter_mut())
                .zip(min.into_iter().zip(max))
            {
                *l = l.min(a);
                *h = h.max(b);
            }
        }
        self.fol = by_placement.into_values().collect();
        self.fol_last = None;
        self.burning = None;
        let first: Vec<_> = self
            .fol
            .iter()
            .take(REPORT_PLACEMENTS)
            .map(|p| (p.centre, p.occluder.radius, p.occluder.mip))
            .collect();
        eden_base::report(&format_args!(
            "foliage the occluder fade tests: {} placements ({} parts; {} mip 2..4 placements \
             untested: top <= 36, no collision data or never-fade); first (centre, layer \
             radius, mip): {first:?}",
            self.fol.len(),
            self.fol.iter().map(|p| p.parts.len()).sum::<usize>(),
            untested.len(),
        ));
    }
}
