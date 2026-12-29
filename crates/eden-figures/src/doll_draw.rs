//! The drawn figures without the world around them: a model's upload, its
//! pose jobs, its cloth at rest, the siblings' order, the auras and the UI
//! dolls' effects. The world's agents (`agent_view`) and the dolls share it.

use std::collections::BTreeMap;

use eden_client::agent_model::VisLatch;
use eden_client::agent_model::ghost::Ghost;
use eden_client::agent_model::{AgentModel, AgentScene};
use eden_render::agent::AgentPart;

use eden_mapdraw::particle_draw::bolt_vertex;

use eden_mapdraw::particle_draw::particles_on;

use eden_mapdraw::particle_draw::sprite;

pub mod aura_link;
mod doll_cloth;
pub mod siblings;
pub use doll_cloth::doll_palettes;
#[cfg(test)]
pub(crate) use doll_cloth::{CLOTH_SETTLE_STEPS, CLOTH_STEP};

/// The uploaded textures by file, cubes by file, and composite atlases by
/// `(model, blit slot)`.
pub type UploadedTextures<'a> = (
    &'a BTreeMap<u32, eden_render::AtlasId>,
    &'a BTreeMap<u32, eden_render::dx9s::cube::CubeId>,
    &'a BTreeMap<(usize, usize), eden_render::AtlasId>,
);

/// Agent model `index`'s part `i` (scene part `id`) gets its programs: a
/// composited part its stage program with the atlas in its layers' composite
/// blit slots (`apply_composited`), any other its own; then the client's own
/// program where the material has one (the skinned DX9S path)
/// -- a composited part's too, its blit layers sampling the
/// atlas (a filled blit slot replaces the layer's texture
/// for every draw path): the pass's blend and alpha test are the
/// client's (the shader's render-state apply sets them absolutely).
///
/// `false`: the part's own program was refused and it has no stage program,
/// so it draws as its plain texture.
pub fn apply_part_programs(
    (stages, dx9s): (
        &mut eden_mapdraw::stage_map::StageMapper,
        Option<&mut eden_mapdraw::dx9s_map::scene::Dx9sMapper>,
    ),
    scene: &mut eden_render::Scene,
    (model, index, i, id): (&AgentModel, usize, usize, eden_render::PartId),
    composited: bool,
    (uploaded, cubes, atlases): UploadedTextures<'_>,
) -> bool {
    let program = model.part_stages(i, stages.mod2x());
    let mut drawn = model.part_dx9s(i).is_none() || matches!(program, Some(Ok(_)));
    if composited {
        let blit = |blit: u8| atlases.get(&(index, usize::from(blit))).copied();
        stages.apply_composited(scene, id, program, uploaded, &blit);
    } else {
        stages.apply(scene, id, program, uploaded);
    }
    if let Some(dx9s) = dx9s {
        let blit = |slot: u8| composited_atlas(atlases, index, slot);
        drawn |= dx9s.apply_agent(scene, id, (model, i), (uploaded, cubes, &blit), AT_LOAD);
    }
    drawn
}

/// A UI doll scene's uploads, shared by every model it loads (the subject
/// and its links) and read again each frame by the world's agent feeds
/// ([`feed_doll_effects`]): the base textures and cubes by `.dat` id, and the
/// stage mapper, whose `uv` keeps the parts whose stages scroll.
pub struct DollUploads {
    stages: eden_mapdraw::stage_map::StageMapper,
    uploaded: BTreeMap<u32, eden_render::AtlasId>,
    cubes: BTreeMap<u32, eden_render::dx9s::cube::CubeId>,
}

impl std::fmt::Debug for DollUploads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DollUploads")
            .field("textures", &self.uploaded.len())
            .field("scrolling", &self.stages.uv.len())
            .finish_non_exhaustive()
    }
}

impl DollUploads {
    /// None yet, for `scene`; no map mod2x.
    pub fn new(scene: &mut eden_render::Scene) -> Self {
        Self {
            stages: eden_mapdraw::stage_map::StageMapper::new(scene, false),
            uploaded: BTreeMap::new(),
            cubes: BTreeMap::new(),
        }
    }

    /// Scene part `part`, if its stages scroll, reads agent `agent`'s
    /// sequence time (the world's `UvScroll::pose_with`).
    pub fn scroll_with(&mut self, part: eden_render::PartId, agent: u32) {
        if let Ok(slot) = usize::try_from(agent) {
            self.stages.uv.pose_with(part, slot);
        }
    }
}

/// A doll's agent scene and each agent's scene parts by model part.
pub type DollWorld<'a> = (
    &'a AgentScene,
    &'a [(u32, &'a [Option<eden_render::PartId>])],
);

/// One frame of a UI doll's effects, fed as the world feeds its agents
/// (`Live::step`'s order): the scrolling stages at each agent's sequence
/// time, the parts its model's tracks hide ([`hide_by_tracks`]),
/// the translated parts' texture transforms and colour, and the particle clouds
/// and lightning (`agent_particle_batches`). `world` is the doll's agent scene
/// and each agent's scene parts by model part; `clock` the frame's step and the
/// global model clock, in seconds.
pub fn feed_doll_effects(
    scene: &mut eden_render::Scene,
    (world, parts): DollWorld<'_>,
    uploads: &mut DollUploads,
    (dt, clock): (f32, f32),
) {
    uploads.stages.uv.advance(
        scene,
        (dt, None),
        |_, _| true,
        |agent| world.pose_tick(u32::try_from(agent).ok()?),
    );
    let global = eden_client::part_stages::model_clock_ticks(clock);
    let indices: BTreeMap<u32, usize> = world.agents().collect();
    for &(agent, ids) in parts {
        let Some(model) = indices.get(&agent).and_then(|&i| world.model(i)) else {
            continue;
        };
        let tick = world
            .pose_tick(agent)
            .unwrap_or(eden_client::part_stages::NO_SEQUENCE_TICK);
        // `None` for a model whose tracks name no part, as most dolls'.
        if let Some(tracks) = world.vis_latch(agent) {
            let parts = ids.iter().enumerate();
            let parts = parts.filter_map(|(i, &part)| Some((i, part?)));
            hide_by_tracks(scene, &tracks, parts, |_| ());
        }
        for (i, part) in ids.iter().enumerate() {
            if let Some(part) = *part {
                feed_translated(scene, (model, i, part), (global, tick));
            }
        }
    }
    let eye = scene.pose().map(|pose| pose.eye);
    let batches = agent_particle_batches(world, (&uploads.stages, &uploads.uploaded), eye, false);
    scene.set_particles(batches);
}

/// Loads `model` into a UI doll's `scene` as [`eden_render::Subject::Character`]
/// at `scale`, drawn as `agent_view`'s `Live::upload_model` draws it in the world: each
/// part's draw state, stage program and DX9S program (else the
/// Armory doll draws a shiny helm flat). Posed at rest; no map mod2x.
pub fn load_doll_model(
    scene: &mut eden_render::Scene,
    model: &AgentModel,
    scale: f32,
) -> Result<(), eden_render::RenderError> {
    let mut uploads = DollUploads::new(scene);
    load_doll_model_parts(scene, &mut uploads, model, scale).map(drop)
}

/// [`load_doll_model`] into `uploads`' scene, answering each model part's
/// scene part (`None` where the part did not load), for a doll posed and fed
/// every frame ([`feed_doll_effects`]).
pub fn load_doll_model_parts(
    scene: &mut eden_render::Scene,
    uploads: &mut DollUploads,
    model: &AgentModel,
    scale: f32,
) -> Result<Vec<Option<eden_render::PartId>>, eden_render::RenderError> {
    const INDEX: usize = 0;
    let DollUploads {
        stages,
        uploaded,
        cubes,
    } = uploads;
    for texture in model.textures() {
        if let std::collections::btree_map::Entry::Vacant(slot) = uploaded.entry(texture.file_id())
        {
            slot.insert(eden_mapdraw::scene_texture::upload(scene, texture)?);
        }
    }
    for cube in model.cubes() {
        if !cubes.contains_key(&cube.file_id)
            && let Some(id) = scene.upload_dx9s_cube(cube.width, cube.height, &cube.faces)?
        {
            cubes.insert(cube.file_id, id);
        }
    }
    let mut atlases = BTreeMap::new();
    for atlas in model.atlases() {
        let id = scene.upload_atlas(atlas.width(), atlas.height(), atlas.pixels())?;
        atlases.insert((INDEX, atlas.slot()), id);
    }
    let mut dx9s = scene
        .dx9s_rig()?
        .map(|rig| eden_mapdraw::dx9s_map::scene::Dx9sMapper::new(&rig));
    let placement = eden_client::agent_model::Placement {
        position: [0.0; 3],
        facing: [0.0, 1.0],
        scale,
    };
    // Its cloth hung as the world's (`doll_palettes`).
    let palettes = doll_palettes(model, &placement);
    let transform = eden_render::Transform::from_basis_scale_translation(
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        scale,
        [0.0; 3],
    );
    let blit = |slot: usize| atlases.get(&(INDEX, slot)).copied();
    // Parts drawn back to front among themselves take the model's one box,
    // as an agent's in the world do, and are keyed below.
    let siblings = siblings::Siblings::of(model);
    let model_box = siblings::model_box(model, scale);
    let mut ids = BTreeMap::new();
    for i in 0..model.len() {
        let Some((
            AgentPart {
                geometry,
                appearance,
            },
            blitted,
        )) = agent_part(model, i, &blit, uploaded)
        else {
            continue;
        };
        let (min, max) = model_box
            .filter(|_| siblings.as_ref().is_some_and(|s| s.holds(i)))
            .unwrap_or_else(|| {
                (
                    geometry.min.map(|v| v * scale),
                    geometry.max.map(|v| v * scale),
                )
            });
        let geometry = eden_render::PartGeometry {
            min,
            max,
            ..geometry
        };
        let id = scene.load(
            eden_render::Subject::Character,
            geometry,
            transform,
            appearance,
        )?;
        ids.insert(i, id);
        apply_part_state(scene, id, model, i);
        apply_part_programs(
            (&mut *stages, dx9s.as_mut()),
            scene,
            (model, INDEX, i, id),
            blitted,
            (&*uploaded, &*cubes, &atlases),
        );
        if let Some(palette) = palettes.get(i) {
            scene.set_palette(id, Some(palette));
        }
    }
    // As the world pass keys them each frame (`Live::sibling_bounds`); a
    // moving doll does so again (`DollMotion::pose`).
    if let Some(siblings) = &siblings {
        siblings.key(scene, &|i| ids.get(&i).copied(), &palettes);
    }
    Ok((0..model.len()).map(|i| ids.get(&i).copied()).collect())
}

/// Agent model part `i` as the agent pass loads it, in model space: the
/// texture by the client's three-way order (`pregame_scene::part_texture`:
/// a FILLED composite blit slot, `blit`, else its own base texture in
/// `uploaded`, else flat) and its draw state's blend and alpha test; with
/// whether the blit slot won. Shared by the world (`agent_view`'s `Live::upload_model`)
/// and the UI dolls ([`load_doll_model`]).
pub fn agent_part<'m>(
    model: &'m AgentModel,
    i: usize,
    blit: &dyn Fn(usize) -> Option<eden_render::AtlasId>,
    uploaded: &BTreeMap<u32, eden_render::AtlasId>,
) -> Option<(AgentPart<'m>, bool)> {
    let (desc, vertices, indices, min, max, slot, texture, alpha_test) = model.part(i)?;
    let state = model
        .part_state(i)
        .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
    let blitted = slot.and_then(blit);
    let atlas = blitted.or_else(|| eden_mapdraw::map_frame::part_atlas(texture, uploaded));
    Some((
        AgentPart {
            geometry: eden_render::PartGeometry {
                desc,
                vertices,
                indices,
                min,
                max,
            },
            appearance: eden_render::PartAppearance {
                base_colour: AGENT_COLOUR,
                atlas,
                blend: eden_mapdraw::part_draw::part_blend(state),
                alpha_test: eden_mapdraw::map_frame::cut_out(alpha_test),
            },
        },
        blitted.is_some(),
    ))
}

/// Part `i` of `model` (scene part `id`) takes its draw state: depth write,
/// band and cull ([`eden_mapdraw::part_draw::apply_draw_state`]), and its LOD
/// ranges, drawing LOD 0 (its whole index block was uploaded). Shared by the
/// world and the UI dolls.
pub fn apply_part_state(
    scene: &mut eden_render::Scene,
    id: eden_render::PartId,
    model: &AgentModel,
    i: usize,
) {
    let state = model
        .part_state(i)
        .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
    eden_mapdraw::part_draw::apply_draw_state(scene, id, state);
    if let Some(windows) = model.part_lods(i) {
        let _known = scene.set_lod_windows(id, windows);
    }
}

/// Agent model `index`'s composite atlas in blit slot `slot`, when the slot
/// is filled.
pub fn composited_atlas(
    atlases: &BTreeMap<(usize, usize), eden_render::AtlasId>,
    index: usize,
    slot: u8,
) -> Option<eden_render::AtlasId> {
    atlases.get(&(index, usize::from(slot))).copied()
}

/// The clock a template's `DX9S` constants are first filled at: the global
/// model clock's start, no sequence.
pub const AT_LOAD: (u64, i32) = (0, eden_client::part_stages::NO_SEQUENCE_TICK);

/// The fallback colour of an untextured agent part.
pub const AGENT_COLOUR: [f32; 3] = [0.62, 0.66, 0.74];

/// The agent and link a drawn id is a linked item of.
/// How one drawn id is posed (`agent_view`'s `Live::pose_frame`); picked on the frame
/// thread, run on the workers.
#[derive(Clone, Copy)]
pub enum PoseJob {
    /// A ghost at its tick.
    At(Option<i32>),
    /// A ghost at its tick under a link frame.
    AtFrame(Option<i32>, eden_client::agent_model::ghost::LinkFrame),
    /// A linked item by its own clock.
    LinkAnimated,
    /// An agent at its state.
    Agent,
}

impl PoseJob {
    /// A ghost's job: at its tick, under its link frame when it has one.
    pub fn ghost(ghost: &Ghost) -> Self {
        match ghost.link_frame() {
            Some(frame) => Self::AtFrame(ghost.tick(), frame),
            None => Self::At(ghost.tick()),
        }
    }

    pub fn pose(
        self,
        world: &AgentScene,
        id: u32,
    ) -> Option<eden_client::agent_model::model::AgentPose> {
        match self {
            Self::At(tick) => world.pose_at(id, tick),
            Self::AtFrame(tick, frame) => world.pose_at_frame(id, tick, frame),
            Self::LinkAnimated => world.link_pose(id),
            Self::Agent => world.pose(id),
        }
    }
}

/// Hides each of `parts` (a model part and its scene part) that the model's
/// own visibility tracks hide as `tracks` reads them
/// (`AgentScene::vis_latch`), shows the others, and tells `hidden` the hidden
/// ones. The world's agents and the UI dolls.
pub fn hide_by_tracks(
    scene: &mut eden_render::Scene,
    (model, latch): &(&AgentModel, VisLatch),
    parts: impl Iterator<Item = (usize, eden_render::PartId)>,
    mut hidden: impl FnMut(eden_render::PartId),
) {
    for (i, part) in parts {
        let hide = model.part_vis_hidden(i, latch);
        let _live = scene.set_hidden(part, hide);
        if hide {
            hidden(part);
        }
    }
}

/// What a translated part's passes read anew this frame, at the global model
/// clock and its agent's sequence time: the texture transforms, each stage's
/// texture-animation channel, and the model colour, its material's colour ramp.
/// Shared by the world's agents and the UI dolls.
pub fn feed_translated(
    scene: &mut eden_render::Scene,
    (model, i, part): (
        &eden_client::agent_model::AgentModel,
        usize,
        eden_render::PartId,
    ),
    (global, tick): (u64, i32),
) {
    let rows = model.part_dx9s_tex_trans(i, global, tick);
    if rows.iter().any(Option::is_some) {
        scene.set_dx9s_tex_trans(part, &rows);
    }
    if let Some(rgba) = model.part_colour(i, global, tick) {
        scene.set_dx9s_model_colour(part, rgba.map(|c| f32::from(c) / 255.0));
    }
}

/// Every agent of `world`'s particle sprites and lightning ribbons this
/// frame (`eden_client::agent_model::{clouds, lightning}`), each through its
/// material's stage program (`stages`, textures `uploaded`); the ribbons face
/// `eye` (none without one); `report`: a cloud without a material is logged.
/// `EDEN_PARTICLES=0` gives none. Shared by the world's agents and the UI
/// dolls.
pub fn agent_particle_batches(
    world: &eden_client::agent_model::AgentScene,
    (stages, uploaded): (
        &eden_mapdraw::stage_map::StageMapper,
        &std::collections::BTreeMap<u32, eden_render::AtlasId>,
    ),
    eye: Option<[f32; 3]>,
    report: bool,
) -> Vec<eden_render::scene::particles::ParticleBatch> {
    use eden_render::scene::particles::ParticleBatch;
    /// One batch of a look's draw state, its alpha test and its material.
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "the material moves into the batch"
    )]
    fn batch(
        (state, alpha_test): (
            eden_client::map_content::geometry::PartDrawState,
            eden_client::map_content::geometry::PartAlphaTest,
        ),
        clamp: eden_render::scene::particles::SlotClamp,
        material: eden_render::StageMaterial,
    ) -> ParticleBatch {
        ParticleBatch {
            material,
            clamp,
            blend: eden_mapdraw::part_draw::part_blend(state),
            depth_write: state.depth_write,
            depth_test: true,
            alpha_test: eden_mapdraw::map_frame::cut_out(alpha_test),
            band: eden_render::DrawBand::new(state.band).unwrap_or(eden_render::DrawBand::OPAQUE),
            sprites: Vec::new(),
            triangles: Vec::new(),
            under: None,
        }
    }
    let mut batches = Vec::new();
    if !particles_on() {
        return batches;
    }
    for (id, index) in world.agents() {
        let Some(model) = world.model(index) else {
            continue;
        };
        for draw in world.cloud_draws(id) {
            let Some(cloud) = model.clouds().get(draw.cloud) else {
                continue;
            };
            let look = &cloud.look;
            let program = look.stages.get(stages.mod2x());
            let Some(material) = stages.sprite_material(program, uploaded) else {
                if report {
                    eden_base::report(&format_args!(
                        "cast: agent {id}: cloud {} has no sprite material ({:?})",
                        draw.cloud,
                        program.err()
                    ));
                }
                continue;
            };
            // The material's 0x2000: each sprite's colour halved.
            let halve = look.halves_colour(stages.mod2x());
            batches.push(ParticleBatch {
                sprites: draw
                    .sprites
                    .iter()
                    .map(|s| sprite(&if halve { s.halved() } else { *s }))
                    .collect(),
                ..batch(
                    (look.state, look.alpha_test),
                    eden_mapdraw::stage_map::slot_clamp(program),
                    material,
                )
            });
        }
        let Some(eye) = eye else {
            continue;
        };
        for (index, triangles) in world.bolt_draws(id, eye) {
            let Some(bolts) = model.lightnings().get(index) else {
                continue;
            };
            let look = &bolts.look;
            let program = look.stages.get(stages.mod2x());
            let Some(material) = stages.sprite_material(program, uploaded) else {
                continue;
            };
            batches.push(ParticleBatch {
                triangles: triangles.iter().map(bolt_vertex).collect(),
                ..batch(
                    (look.state, look.alpha_test),
                    eden_mapdraw::stage_map::slot_clamp(program),
                    material,
                )
            });
        }
    }
    batches
}

/// The client's aura table (`EffectTable::auras`), beside `agent_view::effects::effect_table`.
#[allow(
    clippy::unnecessary_wraps,
    reason = "paired with effect_table, which may be missing"
)]
pub fn aura_table() -> Option<&'static eden_client::agent_model::cast::EffectTable> {
    Some(eden_client::agent_model::cast::EffectTable::auras())
}
