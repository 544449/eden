//! Uploading a map and aiming its passes (`map_view`): one
//! body for the window and the headless shot (`map_shot`).

use eden_client::uv_clock::Placed;
use eden_ui::game::work;

use crate::map_frame::cut_out;
use crate::map_load::clock::MapClock;
use crate::map_load::content::{MapContent, prop_rig};
use crate::map_load::parts::{apply_draw_state, load_foliage_parts, part_blend};
use crate::{MAP_TERRAIN_OPTIONS, PROP_COLOUR, report};

/// The client's reflection detail (choice preference 2 Reflections, the Options
/// window's reflection quality box, which the map prefs store):
/// `crate::options::REFLECT_DETAIL_SWITCH`, else 2 (the
/// level that honours the map's `reflectFlags`).
fn reflection_detail() -> u32 {
    eden_render::switches::var(crate::options::REFLECT_DETAIL_SWITCH)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(REFLECT_DETAIL_DEFAULT)
}
/// See [`reflection_detail`]: the Options row's own default
/// (`eden_client::options`, "Reflections" 3), so a run that applied no prefs
/// reflects what one that did does.
const REFLECT_DETAIL_DEFAULT: u32 = 3;
/// The detail that forces every reflected class on.
const REFLECT_DETAIL_ALL: u32 = 3;
/// At or below this detail the reflection draws no models (props, agents).
const REFLECT_DETAIL_NO_MODELS: u32 = 1;
/// `reflectFlags & 4`: the terrain reflects.
const REFLECT_TERRAIN: u32 = 4;
/// `reflectFlags & 2`: the props reflect.
const REFLECT_PROPS: u32 = 2;
/// `reflectFlags & 1`: the agents reflect.
const REFLECT_AGENTS: u32 = 1;
/// The model classes the water's reflection draws at Reflections `detail`
/// under the map's `reflect_flags`: none at or below detail 1; above it the agents'
/// models when `flags & 1` or detail 3, the props and the foliage when `flags &
/// 2` or detail 3; `agents`: the game's gate (`MapsHud::reflect_agents`).
pub(crate) const fn reflected_classes(
    reflect_flags: u32,
    detail: u32,
    agents: bool,
) -> eden_render::Reflected {
    let models = detail > REFLECT_DETAIL_NO_MODELS;
    let all = detail == REFLECT_DETAIL_ALL;
    let props = models && (reflect_flags & REFLECT_PROPS != 0 || all);
    eden_render::Reflected {
        props,
        foliage: props,
        agents: agents && models && (reflect_flags & REFLECT_AGENTS != 0 || all),
    }
}

/// The ground: mesh and tiles, the map's light and fog, and the baked plate.
fn upload_ground(
    content: &MapContent,
    renderer: &mut impl crate::map_shot::MapSurface,
) -> Result<(), eden_render::RenderError> {
    renderer.load_map_terrain(&content.terrain, &content.tiles)?;
    // **Beside `load_terrain`, not beside `set_terrain_view`.** The client authors
    // one sun per map -- the angle is the tag-8 defaults record's single
    // trailing byte and no zone writes it -- so this is load-time state, and
    // `set_terrain_view` deliberately preserves it across every drag. The whole
    // environment, not just the light.
    renderer.set_terrain_environment(content.env);
    if let Some(plate) = content.lightmap.as_ref() {
        renderer.set_terrain_lightmap(plate)?;
    }
    if let Some(shiny) = content.shiny.as_ref() {
        renderer.set_terrain_shiny(shiny)?;
    }
    // The map's lamps reach the ground too: each chunk's point lights, in
    // `v1` (`TerrainScene::set_map_lights`).
    renderer.set_terrain_map_lights(&content.lighting.points)?;
    // The client's last full-frame draw (`eden_render::post`): environment
    // data like the light above, and set with it.
    renderer.set_post_grey(content.post.and_then(|post| post.grey));
    Ok(())
}

/// A prop or foliage part's geometry, as `Scene::load` and
/// `Scene::reserve_geometry` take it.
fn geometry(
    (desc, vertices, indices, min, max, ..): eden_client::map_content::geometry::PropPartRef<'_>,
) -> eden_render::PartGeometry<'_> {
    eden_render::PartGeometry {
        desc,
        vertices,
        indices,
        min,
        max,
    }
}

/// **The props and the foliage in ONE geometry page**: the bindless record
/// cuts an indirect run at every page switch, and five pages took map 34270
/// from 41 indirect commands to 184 (`Scene::reserve_geometry`). The same
/// parts, and the same `EDEN_SKIP` masks, as the two load loops.
fn reserve_map_geometry(
    scene: &eden_render::Scene,
    content: &MapContent,
) -> Result<(), eden_render::RenderError> {
    let skip = crate::map_shot::skip();
    scene.reserve_geometry(
        (0..)
            .map_while(|index| Some((content.props.part(index)?, content.props.part_lods(index))))
            .filter(|_| !skip.props())
            .map(|(part, lods)| {
                let mut part = geometry(part);
                if let Some(((desc, indices), ..)) = lods {
                    (part.desc, part.indices) = (desc, indices);
                }
                part
            })
            .chain(
                // One upload per foliage template; its placements are
                // instances (`load_foliage_parts`).
                (0..)
                    .map_while(|index| content.foliage.template(index))
                    .filter(|_| !skip.foliage())
                    .map(geometry),
            ),
    )
}

/// Uploads a map's ground, sky, water, props and foliage onto `renderer` --
/// the window or the headless shot, through one body so the two cannot upload
/// different things (`map_shot`'s module docs).
///
/// **The ground does not enter `Scene`.** It is drawn by the terrain pass,
/// which is recorded first so its depth rejects everything behind it; `Scene`
/// holds the props alone, under [`Subject::Props`](eden_render::Subject).
#[allow(
    clippy::too_many_lines,
    reason = "one body for the window and the shot (above); the DX9S mapper's three lines took it past 100"
)]
/// Whether the refraction props draw (`EDEN_HEAT_HAZE`, default on).
fn heat_haze_enabled() -> bool {
    eden_render::switches::on("EDEN_HEAT_HAZE")
}

pub(crate) fn upload_map(
    content: &MapContent,
    renderer: &mut impl crate::map_shot::MapSurface,
    clock: &mut MapClock,
) -> Result<usize, eden_render::RenderError> {
    let environment = upload_environment(content, renderer, clock)?;
    upload_props(content, renderer, clock, environment)
}

/// What the frames of the map that loads now are drawn with, where the shadow
/// map drawn is of the mode `drawn`.
pub(super) fn coming_day(
    clock: &MapClock,
    drawn: eden_render::shadow::settings::ShadowMode,
) -> eden_render::ComingDay {
    eden_render::ComingDay {
        fires: crate::day_lights::ahead(clock),
        ..clock.day.coming(drawn)
    }
}

/// What [`upload_environment`] hands [`upload_props`]: the texture counts
/// before and after the ground, sky and water, for the props' report.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EnvironmentUploaded {
    textures: (eden_render::TextureStats, eden_render::TextureStats),
}

/// [`upload_map`]'s first half: the ground, the scene's haze and lights, the
/// sky and the water. The window's map switch runs the halves in separate
/// frames behind its loading screen (`map_view::load`); the shot runs both.
pub(crate) fn upload_environment(
    content: &MapContent,
    renderer: &mut impl crate::map_shot::MapSurface,
    clock: &mut MapClock,
) -> Result<EnvironmentUploaded, eden_render::RenderError> {
    let mut timing = crate::load_clock::LoadClock::start();
    let textures_before = eden_render::texture_stats();
    // The textures noted for a pack swap were the last
    // map's (`crate::mod_swap`).
    crate::scene_texture::forget();
    // The latch picks a pixel-shader material's compiled-in `.amat`
    // (`eden_client::layered_ps`), as in the client.
    eden_client::layered_ps::set_map_mod2x(content.lighting.mod2x);
    // Every sink below takes the DEFAULTS' haze (`content.env`), so the next
    // `aim_map` must hand the zone blend over again even if it has not moved:
    // the window's clock outlives a map load (Gadd's -> Sparkfly is one file).
    clock.forget_zones();
    // The day's sun is this map's from here, not from its first frame.
    let sun = content.terrain_light.map(|light| light.sun_direction);
    clock.day.shine(sun);
    clock.day.canopy =
        (content.sky.as_ref()).is_some_and(eden_client::map_content::sky::MapSky::has_canopy);
    // The defaults' shadow strength too (`forget_zones`
    // forgets the overcast; the shadow map outlives the load).
    renderer.set_shadow_weather(eden_render::shadow::ShadowWeather::NONE);
    // The precipitation's atlases and ground belong to the old map.
    clock.weather.forget_precipitation();
    // So do the heights its rain lands on: kept, they stand in for the new
    // map's until those are read back.
    renderer.set_occlusion(false)?;
    // A fresh sweep for the fresh parts (the same file may load again).
    clock.vis = None;
    // First, so that the ground and the parts are loaded for it.
    renderer.expect_day(coming_day(clock, renderer.shadow_mode()))?;
    upload_ground(content, renderer)?;
    timing.lap("ground");
    // **THE PROPS AND THE WATER TAKE THE SAME HAZE**, off the terrain's own
    // environment rather than from `content.sky` a second and third time --
    // see `map_frame::scene_haze`, which carries why.
    //
    // Applied before `scene()`'s early return, because a window built with no
    // depth attachment has no props to fog and the pair must still be in hand
    // for the water below.
    let fog = crate::map_frame::scene_haze(&content.env);
    if let Some(scene) = renderer.world_scene() {
        scene.set_fog(fog.0, fog.1)?;
        // Props take the ground's sun, not the doll's rig (`map_light`).
        scene.set_rig(prop_rig(&content.lighting))?;
        // The map's LITE lamps, selected per draw (`Scene::set_map_lights`).
        scene.set_map_lights(&content.lighting.points)?;
    }

    // **The sky is uploaded, and the map's own textures bound after it.**
    // `load_sky` builds a fresh pass, so the two `set_` calls have to
    // follow it rather than precede it. A map with no sky drops the last
    // map's rather than keeping it: two maps do not share a horizon.
    match content.sky.as_ref() {
        Some(sky) => renderer.load_map_sky(sky)?,
        None => renderer.clear_sky(),
    }
    timing.lap("sky");

    // The two authored colours go in with the disc: `WaterShading::new` is
    // where `absorption.a` gets the client's `[1, 254]` clamp, so there is
    // no path that skips it.
    match content.water.as_ref() {
        Some((water, disc)) => {
            renderer.load_map_water(
                water,
                disc,
                // **THE SAME HAZE PAIR THE TERRAIN AND THE PROPS GET**, off
                // the one `content.env` rather than read from `content.sky` a
                // third time. The sea meets the fogged shore along its whole
                // edge and the fogged horizon along the rest, so a second
                // source for this colour is a seam on both.
                eden_render::water::WaterShading::new(water.pattern, water.absorption)
                    .with_fog(fog.0, fog.1),
            )?;
        }
        None => renderer.clear_water(),
    }
    timing.lap("water + shore");
    report(&format_args!(
        "{}",
        timing.line(&format!(
            "map {} load (upload 1/2: ground, sky, water)",
            content.file_id
        ))
    ));
    Ok(EnvironmentUploaded {
        textures: (textures_before, eden_render::texture_stats()),
    })
}

/// [`upload_map`]'s second half: the props' and foliage's textures and
/// parts, their stage programs, the horizon cull's bins. `0` parts on a
/// surface with no scene.
#[allow(
    clippy::too_many_lines,
    reason = "one upload pass over the map's props, in order"
)]
pub(crate) fn upload_props(
    content: &MapContent,
    renderer: &mut impl crate::map_shot::MapSurface,
    clock: &mut MapClock,
    environment: EnvironmentUploaded,
) -> Result<usize, eden_render::RenderError> {
    let mut timing = crate::load_clock::LoadClock::start();
    let (textures_before, environment_textures) = environment.textures;
    let Some(scene) = renderer.world_scene() else {
        return Ok(0);
    };
    // **The ground is drawn by the terrain pass and never loaded here**,
    // so `Scene` has to be TOLD its extent. Without this, `union_bounds`
    // is the props alone, `chosen_pose_camera` fits near/far to them, and
    // the two passes write one depth buffer under two different depth
    // mappings -- which sinks the props into the ground over a band of
    // camera distances.
    //
    // `Subject::Environment` is the right variant by its own definition:
    // *"the chapter's environment: its backdrop, its sky, its terrain"*.
    //
    // **`content.depth`, not `terrain.bounds()`**, so the disc is in it:
    // `aim` fits the terrain and sky matrix to the same box, and the two
    // passes sharing one depth attachment must share one depth mapping.
    let (ground_min, ground_max) = content.depth;
    scene.declare_bounds(eden_render::Subject::Environment, ground_min, ground_max);
    // The props' own textures, uploaded once per distinct `.dat` id before
    // the first part is loaded, and keyed by that id. `eden-client` has
    // already de-duplicated the list, so this is one upload per texture and
    // not one per part -- Divine Coast's 1,974 parts name far fewer.
    let mut uploaded = std::collections::BTreeMap::new();
    for texture in content
        .props
        .textures()
        .iter()
        .chain(content.foliage.textures())
    {
        if uploaded.contains_key(&texture.file_id()) {
            continue;
        }
        // Queued, not uploaded: one submission for all of them
        // at the next frame's start rather than a submit and a fence wait
        // each, as an agent model's textures go (`agent_view`). Both
        // `MapSurface`s' frames submit the queue (`Scene::queue_atlas`), and
        // no part draws before that frame.
        let atlas = crate::scene_texture::queue(scene, texture)?;
        uploaded.insert(texture.file_id(), atlas);
    }
    timing.lap("textures");
    let (decode_wall, decoded) = eden_client::scene::geometry::texture_decode_totals();
    report(&format_args!(
        "map {} textures: ground + sky + water {}; props + foliage {} ({}); scene-texture \
         decode so far {decoded} textures in {:.1} ms wall",
        content.file_id,
        environment_textures.since(textures_before),
        eden_render::texture_stats().since(environment_textures),
        crate::scene_texture::census(
            content
                .props
                .textures()
                .iter()
                .chain(content.foliage.textures())
        ),
        decode_wall.as_secs_f64() * 1000.0,
    ));

    let mut stages = crate::stage_map::StageMapper::new(scene, content.lighting.mod2x);
    let mut dx9s = crate::dx9s_map::scene::Dx9sMapper::new(&prop_rig(&content.lighting))
        .halving(content.halves_shader_light);
    let mut prop_cubes = std::collections::BTreeMap::new();
    for cube in content.props.cubes() {
        if let Some(id) = scene.upload_dx9s_cube(cube.width, cube.height, &cube.faces)? {
            prop_cubes.insert(cube.file_id, id);
        }
    }
    dx9s.set_prop_cubes(prop_cubes);
    // The device's `BloomAmount` a material may read unrecorded.
    dx9s.set_device_bloom(
        content.post.map_or(0.0, |post| post.bloom),
        eden_render::switches::on(crate::death_tint::POST_PROCESS_SWITCH),
    );
    // Heat haze (`EDEN_HEAT_HAZE=0`: off): a map with refraction props gets
    // the scene copy their blit-slot-5 samplers read (the post surface).
    let hazes = (0..content.props.len())
        .any(|i| content.props.part_dx9s(i).is_some_and(|t| t.post_surface));
    if hazes && heat_haze_enabled() {
        match scene.scene_copy_atlas() {
            Ok(atlas) => dx9s.set_scene_copy(Some(atlas)),
            Err(error) => report(&format_args!("heat haze: no scene copy: {error}")),
        }
    }
    let mut parts = 0_usize;
    let mut textured = 0_usize;
    let mut refraction = 0_usize;
    let mut index = 0_usize;
    let mut vis_tally = super::vis::BinTally::default();
    let skip_props = crate::map_shot::skip().props();
    reserve_map_geometry(scene, content)?;
    timing.lap("geometry page");
    let lights = crate::stage_map::PropLights::of(&content.props);
    while let Some((desc, vertices, indices, min, max, texture, alpha_test)) =
        content.props.part(index).filter(|_| !skip_props)
    {
        // A geoset with LODs uploads its whole index block, drawn at LOD 0.
        let lods = content.props.part_lods(index);
        let (desc, indices) = lods.map_or((desc, indices), |(whole, ..)| whole);
        // **A lookup, never a `texture.is_some()` test.** An id whose ATEX
        // would not decode carries no entry here, and the part must then
        // fall back to `PROP_COLOUR`. Binding a placeholder atlas for it
        // instead would draw the part OPAQUE BLACK -- `Atlas::new` starts
        // transparent and `mesh.frag` discards alpha and writes 1.0 --
        // which is the defect once found on
        // the character path. There is deliberately no empty atlas to bind.
        let atlas = crate::map_frame::part_atlas(texture, &uploaded);
        if atlas.is_some() {
            textured = textured.saturating_add(1);
        }
        let state = content
            .props
            .part_state(index)
            .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
        let id = scene.load(
            eden_render::Subject::Props,
            eden_render::PartGeometry {
                desc,
                vertices,
                indices,
                min,
                max,
            },
            // The prop's placement is already baked into its vertices, so
            // the part needs no placing. When `Scene` can upload a mesh
            // once and draw it many times, this becomes the instance's own
            // transform and the bake goes away.
            eden_render::Transform::IDENTITY,
            eden_render::PartAppearance {
                // The FALLBACK, not the colour. `mesh.frag` draws
                // `base_colour` only where a part has no atlas or no
                // texcoord, so a textured prop never wears this hue.
                // One hue for every prop rather than `PART_COLOURS` cycled.
                base_colour: PROP_COLOUR,
                atlas,
                // `MapProps::part`'s seventh value is the
                // material's alpha test, so a fence, a grate and a
                // leafy-branch prop cut out like the client's.
                //
                // `blend` and the draw state come from `part_state`, exactly
                // as in `load_foliage_parts`: the two call sites must not
                // drift apart.
                blend: part_blend(state),
                alpha_test: cut_out(alpha_test),
            },
        )?;
        apply_draw_state(scene, id, state);
        let _live = scene.set_sort_bound(id, content.props.part_bound(index));
        if let Some((_, windows, at, size)) = lods
            && scene.set_lod_windows(id, windows)
        {
            let _known = scene.set_lod_anchor(id, at.map(|at| (at, size)));
        }
        let (scrolling, origin) = (stages.uv.len(), content.props.part_origin(index));
        scene.set_model_file(id, origin.map(|o| o.model_id));
        super::vis::bin_part(
            (&content.vis, &content.props),
            scene,
            id,
            origin.map(|o| o.instance),
            &mut vis_tally,
        );
        stages.apply_prop(scene, id, (&content.props, &lights), index, &uploaded);
        dx9s.apply_prop(id, &content.props, index, &uploaded);
        // A refraction program (heat haze) samples the scene copy in blit
        // slot 5: hidden until its translated passes take it
        // (`Dx9sMapper::finish_props` shows it): a du/dv plate is never
        // drawn as albedo.
        if content
            .props
            .part_dx9s(index)
            .is_some_and(|technique| technique.post_surface)
        {
            let _live = scene.set_hidden(id, true);
            // A refraction plane never casts (the client's shadow pass draws
            // no post-list model).
            let _live = scene.set_casts_shadow(id, false);
            refraction = refraction.saturating_add(1);
        }
        let placed = origin.map(|o| Placed::Prop(o.instance));
        stages.uv.after_part(placed, scrolling, (min, max));
        clock.props.loaded(id);
        parts = parts.saturating_add(1);
        index = index.saturating_add(1);
    }
    timing.lap("prop parts");
    dx9s.finish_props(scene, &content.props, &uploaded);
    scene.set_screen_light(clock.day.screen_light());
    timing.lap("dx9s pipelines + sets");
    let mut foliage_binned = 0_usize;
    // Every part `bin` sees, with its foliage index.
    let mut foliage_placed = Vec::new();
    let mut binner =
        super::vis::foliage_binner(&content.vis, &content.foliage, &mut foliage_binned);
    let shadowed = crate::map_load::parts::foliage_terrain_shadow(
        &content.foliage,
        content
            .lightmap
            .as_deref()
            .map(|plate| (plate, content.env.lightmap_placement)),
    );
    let (foliage_parts, foliage_textured) = load_foliage_parts(
        scene,
        &content.foliage,
        &uploaded,
        &mut stages,
        (false, Some(&mut dx9s), &shadowed),
        &mut |scene: &mut eden_render::Scene, id: eden_render::PartId, index: usize| {
            foliage_placed.push((index, id));
            binner(scene, id, index);
        },
    )?;
    drop(binner);
    timing.lap("foliage parts");
    // After the stages (and every scrolling part): an instance copies its
    // template's draw state.
    clock.props.set_uv(stages.uv.finish());
    clock
        .props
        .bind(&content.props, scene, |scene, id, instance| {
            super::vis::bin_part(
                (&content.vis, &content.props),
                scene,
                id,
                Some(instance),
                &mut vis_tally,
            );
        });
    report(&format_args!(
        "map {}: horizon cull: {} prop parts and instance copies binned ({} outside the map \
         rect, never drawn), {} never culled; {foliage_binned} foliage parts binned by zone chunk",
        content.file_id, vis_tally.binned, vis_tally.outside, vis_tally.always
    ));
    // After `bind`, which replaces the clock's effects with the props'.
    clock.props.halves_shader_light = content.halves_shader_light;
    clock.props.add_effects(scene, content.foliage.effects());
    clock.props.bind_foliage(&content.foliage, &foliage_placed);
    clock.props.load_effects(scene, content.lighting.mod2x);
    timing.lap("scrolling + posed");
    report(&format_args!("{}", stages.tally.line(content.file_id)));
    report(&format_args!("{}", dx9s.line(scene.dx9s_enabled())));
    report(&format_args!("{}", dx9s.authored_line()));
    report(&format_args!("{}", scene.dx9s_caster_census()));
    report(&format_args!(
        "refraction props: {refraction} parts sample the scene copy (blit slot 5); the \
         translated ones draw after the OIT composite, the rest stay hidden"
    ));
    parts = parts.saturating_add(foliage_parts);
    textured = textured.saturating_add(foliage_textured);
    report(&format_args!(
        "map props uploaded: {textured} of {parts} parts draw their own texture ({} of them \
         foliage), {} fall back to the flat colour, from {} uploaded textures",
        foliage_parts,
        parts.saturating_sub(textured),
        uploaded.len(),
    ));
    report(&format_args!(
        "{}",
        timing.line(&format!("map {} load (upload 2/2: props)", content.file_id))
    ));
    Ok(parts)
}

/// The map's foliage loaded after the map showed (`map_view::load`): its
/// textures, its parts marked to fade in
/// (`Scene::set_fade_in`), and its scrolling channels joined to the clock's.
/// Returns the parts loaded.
///
/// # Errors
///
/// As [`upload_map`].
#[allow(clippy::similar_names, reason = "the binner and what it binned")]
pub(crate) fn upload_foliage(
    foliage: &eden_client::map_content::foliage::draw::MapFoliage,
    renderer: &mut impl crate::map_shot::MapSurface,
    clock: &mut MapClock,
    (mod2x, vis, plate): (
        bool,
        &eden_client::map_content::vis::MapVis,
        Option<(&eden_render::terrain::lightmap::LightmapArray, [f32; 4])>,
    ),
) -> Result<usize, eden_render::RenderError> {
    let mut timing = crate::load_clock::LoadClock::start();
    let Some(scene) = renderer.world_scene() else {
        return Ok(0);
    };
    let textures_before = eden_render::texture_stats();
    let mut uploaded = std::collections::BTreeMap::new();
    for texture in foliage.textures() {
        if uploaded.contains_key(&texture.file_id()) {
            continue;
        }
        // Queued, as `upload_props`'.
        let atlas = crate::scene_texture::queue(scene, texture)?;
        uploaded.insert(texture.file_id(), atlas);
    }
    timing.lap("textures");
    report(&format_args!(
        "map foliage textures: {}",
        eden_render::texture_stats().since(textures_before)
    ));
    scene.reserve_geometry(
        (0..)
            .map_while(|index| foliage.template(index))
            .map(geometry),
    )?;
    let mut stages = crate::stage_map::StageMapper::new(scene, mod2x);
    // The translated passes take the rig the props' did.
    let mut dx9s = scene.dx9s_rig()?.map(|rig| {
        crate::dx9s_map::scene::Dx9sMapper::new(&rig).halving(clock.props.halves_shader_light)
    });
    let mut binned = 0_usize;
    // Every part `bin` sees, with its foliage index.
    let mut placed = Vec::new();
    let mut binner = super::vis::foliage_binner(vis, foliage, &mut binned);
    let shadowed = crate::map_load::parts::foliage_terrain_shadow(foliage, plate);
    // The props' scrolling parts, lent to the foliage's stage mapper and
    // given back even when the load fails.
    let mut uv = clock.props.take_uv();
    let loaded = lend(
        &mut uv,
        &mut stages,
        |s| &mut s.uv,
        crate::uv_scroll::UvScroll::finish,
        |stages| {
            load_foliage_parts(
                scene,
                foliage,
                &uploaded,
                stages,
                (true, dx9s.as_mut(), &shadowed),
                &mut |scene: &mut eden_render::Scene, id: eden_render::PartId, index: usize| {
                    placed.push((index, id));
                    binner(scene, id, index);
                },
            )
        },
    );
    clock.props.set_uv(uv);
    let (parts, _) = loaded?;
    drop(binner);
    clock.props.add_effects(scene, foliage.effects());
    clock.props.bind_foliage(foliage, &placed);
    clock.props.load_effects(scene, mod2x);
    timing.lap("foliage parts");
    if let Some(dx9s) = dx9s.as_ref() {
        report(&format_args!(
            "{}",
            dx9s.line_of("foliage parts", scene.dx9s_enabled())
        ));
        report(&format_args!("{}", scene.dx9s_caster_census()));
    }
    report(&format_args!(
        "{}",
        timing.line(&format!(
            "map foliage after the map showed ({parts} parts, {binned} binned by zone chunk)"
        ))
    ));
    Ok(parts)
}

/// Hands the zone-blended haze and light last recorded on `clock` (the
/// defaults' where it holds none) to every pass that fogs or lights: the
/// terrain, the props (their rig, which the translated passes and the
/// characters' fill read, and their frame block), the water and its
/// shore -- the sinks `upload_map` fed the defaults' at load. A failed write
/// is reported and the frame draws with the old values.
///
/// The overcast last handed ([`MapClock::weather_tick`]) on
/// that haze and light (`eden_client::weather::overcast`), the map's own
/// light where no zone light is held; and on the sun shadow's strength and
/// the sunless parts' share of it. At no overcast both functions return
/// their input bit for bit and no light is taken that was not before. Day
/// and Night's hour (`eden_client::day_night::light`) comes before it, by the
/// same rule, and turns the sun; its shadows' strength is on the overcast's,
/// and their colour on the ground's and the props' ambient light.
///
/// Returns the hour's and the weather's light on the water
/// ([`water_light`]), `None` where neither changes the light.
fn apply_environment(
    content: &MapContent,
    clock: &MapClock,
    renderer: &mut impl crate::map_shot::MapSurface,
) -> Option<[f32; 3]> {
    use eden_client::day_night::light as hour;
    use eden_client::map_content::shore::{foam_ambient, foam_tint};
    use eden_client::weather::overcast;
    let weather = clock.weather.applied();
    let day = clock.day.light();
    let mut env = content.env;
    if let Some((colour, params)) = clock.haze {
        env.fog_params = params;
        env.fog_colour = [colour[0], colour[1], colour[2], 0.0];
    }
    let [r, g, b, _] = env.fog_colour;
    (env.fog_colour, env.fog_params) = clock.day.fog(&weather, ([r, g, b], env.fog_params));
    // `/cam fog off`: every pass below draws unfogged.
    if !clock.fog_shown() {
        env.fog_params = crate::map_frame::FOG_DISABLED;
    }
    let mut sun_intensity = content.sun_intensity;
    let changed = day.is_some() || overcast::changes_light(&weather);
    let zone_light = clock
        .light
        .or_else(|| content.terrain_light.filter(|_| changed));
    // The hour first, the weather on it.
    let lit = |light| overcast::light(&weather, hour::light(day, light));
    // The water takes both as the ground does.
    let water = zone_light
        .filter(|_| changed)
        .map(|light| water_light(light, lit(light)));
    let (shadows, tint) = clock.day.shadows.under(&weather);
    let zone_light = zone_light.map(|light| hour::shade(lit(light), tint));
    if let Some(light) = zone_light {
        if day.is_some() {
            env = env.with_sun_direction(light.sun_direction);
        }
        env = env.with_light(eden_render::light::terrain_light(
            light.sun_bgr,
            light.sun_intensity,
            light.ambient_bgr,
            light.ambient_intensity,
            light.sun_direction,
        ));
        sun_intensity = Some(light.sun_intensity);
    }
    renderer.set_terrain_environment(env);
    // The sun's shadows weaken and soften under the overcast, and with a low
    // sun or the moon (all exactly 1.0 at none).
    renderer.set_shadow_weather(shadows);
    let fog = crate::map_frame::scene_haze(&env);
    if let Err(error) = renderer.set_water_fog(fog.0, fog.1) {
        report(&format_args!(
            "the water's zone haze was not applied: {error}"
        ));
    }
    // The foam takes the ground's light: the zone's, else the map's own.
    if let Some(light) = zone_light.or(content.terrain_light)
        && let Err(error) = renderer.set_shore_light(foam_tint(&light), foam_ambient(&light))
    {
        report(&format_args!(
            "the shore's zone light was not applied: {error}"
        ));
    }
    if let Some(scene) = renderer.world_scene() {
        // The lamps stay as loaded (`set_map_lights`); the rig reads none of
        // them.
        let lighting = eden_render::map_light::MapLighting::from_env(&env, Vec::new())
            .with_character_fill(sun_intensity.unwrap_or(0.0));
        let mut rig = prop_rig(&lighting);
        // The sunless parts' share of the sun shadow, as the sun's.
        rig.omni_count[3] *= shadows.strength_scale;
        if day.is_some() {
            // The parts' light constants hold the map's own sun.
            rig = rig.with_constant_sun(content.lighting.sun_colour);
            rig = rig.with_painted_light(water.unwrap_or([1.0; 3]));
        }
        let applied = scene
            .set_fog(fog.0, fog.1)
            .and_then(|()| scene.set_rig(rig));
        if let Err(error) = applied {
            report(&format_args!(
                "the props' zone haze and light were not applied: {error}"
            ));
        }
    }
    water
}

// The weather on the water.

/// The smallest flat-ground light a channel may have for [`water_light`] to
/// divide by it; below it the channel is kept.
const WATER_LIGHT_FLOOR: f32 = 1e-4;

/// How the weather changes the light on a flat ground, per RGB channel: the
/// terrain's lit factor (`terrain_light`'s `diffuse_plus_ambient`, ambient plus
/// the sun at its elevation, saturated) under `weathered` over the same under
/// `zone`. The water's two colours take it ([`weathered_water_colour`]): the
/// client lights no water (its colours are authored), and without this the sea
/// stayed bright under an overcast that darkened the shore beside it.
fn water_light(
    zone: eden_client::map_content::sky::MapTerrainLight,
    weathered: eden_client::map_content::sky::MapTerrainLight,
) -> [f32; 3] {
    let lit = |l: eden_client::map_content::sky::MapTerrainLight| {
        eden_render::light::terrain_light(
            l.sun_bgr,
            l.sun_intensity,
            l.ambient_bgr,
            l.ambient_intensity,
            l.sun_direction,
        )
        .diffuse_plus_ambient
    };
    let (before, after) = (lit(zone), lit(weathered));
    core::array::from_fn(|c| {
        let b = before.get(c).copied().unwrap_or(0.0);
        let a = after.get(c).copied().unwrap_or(0.0);
        if b > WATER_LIGHT_FLOOR { a / b } else { 1.0 }
    })
}

/// A water colour (`pattern` or `absorption`, RGBA `0..=1`) under the
/// weather's `light` ([`water_light`]): RGB scaled and saturated, alpha
/// kept; the colour itself with no light.
fn weathered_water_colour(colour: [f32; 4], light: Option<[f32; 3]>) -> [f32; 4] {
    let Some(light) = light else {
        return colour;
    };
    let [r, g, b, a] = colour;
    let [lr, lg, lb] = light;
    [
        (r * lr).clamp(0.0, 1.0),
        (g * lg).clamp(0.0, 1.0),
        (b * lb).clamp(0.0, 1.0),
        a,
    ]
}

/// Hands the water its two colours under the weather's `light`.
fn set_water_colours(
    renderer: &mut impl crate::map_shot::MapSurface,
    (pattern, absorption): ([f32; 4], [f32; 4]),
    light: Option<[f32; 3]>,
) {
    let applied = renderer.set_water_colours(
        weathered_water_colour(pattern, light),
        weathered_water_colour(absorption, light),
    );
    if let Err(error) = applied {
        report(&format_args!(
            "the water's zone colours were not applied: {error}"
        ));
    }
}

/// The horizon cull's sea on a map without water. Assumed: zero (no record
/// writes it).
const NO_WATER_SEA: f32 = 0.0;

/// A zone-blended haze: its colour and its four fog operands.
type ZoneHaze = ([f32; 3], [f32; 4]);

/// The haze the environment volumes blend at the look-at point
/// (`HazeZones`) and whether it moved since last applied; the caller gives the
/// shell's rim the colour. `None` on a map with no sky.
fn zone_haze(
    content: &MapContent,
    orbit: &eden_render::controls::Orbit,
    clock: &mut MapClock,
) -> (Option<ZoneHaze>, bool) {
    let Some(sky) = content.sky.as_ref() else {
        return (None, false);
    };
    let [fx, fy, _] = orbit.focus();
    let haze = sky.haze_at([fx, fy]);
    (Some(haze), clock.haze_moved(haze))
}

/// Whether the map light the environment volumes blend at the look-at point
/// (`LightZones`, every frame) moved since last applied, recording it on
/// `clock`. `false` on a map whose volumes never move it.
fn zone_light(
    content: &MapContent,
    orbit: &eden_render::controls::Orbit,
    clock: &mut MapClock,
) -> bool {
    let Some(zones) = content.light_zones.as_ref() else {
        return false;
    };
    let [fx, fy, _] = orbit.focus();
    zones
        .at([fx, fy])
        .is_some_and(|light| clock.light_moved(light))
}

/// Hands every pass **one matrix**, computed once, on the window or the shot.
///
/// # This is the invariant, not a convenience
///
/// The terrain takes a `view_proj`; `Scene` takes an eye and a target and
/// builds its own. They agree only because every input agrees: the same `up`
/// and field of view, the same aspect from the same extent, and the same
/// near/far pair -- [`eden_render::camera::CLIENT_NEAR_FAR`]. Get it wrong and
/// the ground and the props are drawn from two viewpoints, which reads as a
/// decode fault rather than a camera one.
///
/// **The client's planes, not a fit to `content.depth`**, and the camera at the
/// origin rather than at the eye: both are `map_frame::frame_views`. `depth`
/// still earns its keep -- [`upload_map`] declares it to `Scene`.
/// The water the environment volumes blend at the look-at point
/// (`eden_client::map_content::water::WaterZones`): its scalars for this frame, its
/// colours and its winner's textures handed to the water pass when they moved. `None` on
/// a map whose volumes select no water (the caller draws the defaults record, if it
/// draws); `Some(None)` where the blend is not drawn, and the surface is hidden: the
/// draw is gated on the blended record's `absorption.A | pattern.A`, every frame.
#[allow(
    clippy::option_option,
    reason = "three answers: no zoning, the blend hidden, the blended record"
)]
fn zone_water(
    global: &eden_client::map_content::water::MapWater,
    orbit: &eden_render::controls::Orbit,
    clock: &mut MapClock,
    renderer: &mut impl crate::map_shot::MapSurface,
    light_moved: bool,
) -> Option<Option<eden_client::map_content::water::MapWater>> {
    let [fx, fy, _] = orbit.focus();
    let zoned = global.zoned([fx, fy])?;
    let Some(water) = zoned.water else {
        return Some(None);
    };
    let (record, colours) = clock.water_moved(zoned.record, [water.pattern, water.absorption]);
    // And again when the weather's light on it moved.
    if colours || light_moved {
        set_water_colours(
            renderer,
            (water.pattern, water.absorption),
            clock.weather.water_light(),
        );
    }
    if record && let Some(variant) = global.variant(zoned.record) {
        let applied = renderer.set_water_textures(
            variant.pattern_texture.as_ref(),
            variant.perturb_texture.as_ref(),
        );
        if let Err(error) = applied {
            report(&format_args!(
                "the water's zone textures were not applied: {error}"
            ));
        }
    }
    Some(Some(water))
}

/// The water's planar reflection this frame: the mirrored
/// sky `mirror`, and from the eye mirrored in the sea plane at `plane_z` the
/// terrain and the model classes the water render
/// gates -- the sky at every detail (0 "None" is the sky alone); the terrain
/// when the detail is above 0 and `reflectFlags & 4` or the detail is 3
/// ("All"); models only above 1 ([`reflected_classes`]).
fn aim_reflection(
    renderer: &mut impl crate::map_shot::MapSurface,
    (water, plane_z): (&eden_client::map_content::water::MapWater, f32),
    pose: eden_render::ScenePose,
    mirror: Option<eden_render::sky::SkyFrame>,
    agents_gate: Option<bool>,
) {
    let [ex, ey, ez] = pose.eye;
    let detail = reflection_detail();
    let terrain_eye = (mirror.is_some()
        && detail > 0
        && (water.reflect_flags & REFLECT_TERRAIN != 0 || detail == REFLECT_DETAIL_ALL))
        .then(|| [ex, ey, 2.0f32.mul_add(plane_z, -ez)]);
    // The models (props, foliage and the agents), from the
    // eye AND target mirrored in the plane.
    let [tx, ty, tz] = pose.target;
    // The agents only when `MapsHud::reflect_agents` says so (an explorable
    // instance whose mission carries `0x20000`); an outpost's water reflects no
    // agents.
    let classes = reflected_classes(water.reflect_flags, detail, agents_gate.unwrap_or(true));
    if let Some(scene) = renderer.world_scene() {
        scene.set_reflected(classes);
    }
    let props = (mirror.is_some() && classes.any()).then(|| {
        let pose = eden_render::ScenePose {
            eye: [ex, ey, 2.0f32.mul_add(plane_z, -ez)],
            target: [tx, ty, 2.0f32.mul_add(plane_z, -tz)],
        };
        (pose, plane_z)
    });
    renderer.set_water_reflection_view(mirror);
    renderer.set_water_reflection_eye(terrain_eye);
    renderer.set_water_reflection_props(props);
}

#[allow(clippy::too_many_lines, reason = "one aim, step by step")]
#[allow(
    clippy::items_after_statements,
    reason = "a once-only report local to its arm"
)]
pub(crate) fn aim_map(
    content: &MapContent,
    orbit: &eden_render::controls::Orbit,
    viewport: &eden_render::controls::Viewport,
    clock: &mut MapClock,
    renderer: &mut impl crate::map_shot::MapSurface,
) {
    let (aspect, fov_y) = (viewport.aspect(), viewport.fov_y_radians());
    // A shot holds the scene's own clocks (the sway, `grTime`)
    // with the water's.
    if let Some(scene) = renderer.world_scene() {
        scene.hold_clock(clock.water_hold);
        scene.freeze_clocks(clock.frozen());
    }
    let Some((view_proj, mut sky_frame)) =
        crate::map_frame::frame_views(orbit, aspect, fov_y, content.sky.as_ref())
    else {
        return;
    };
    // Both blends first: one apply when either moved.
    let (haze, haze_moved) = zone_haze(content, orbit, clock);
    let light_moved = zone_light(content, orbit, clock);
    // And while the overcast eases. A map
    // whose sky did not load is not weathered (a failed-load guard; the
    // indoor rule is `climate::sheltered`, in `MapWeather`).
    clock.weather.set_outdoors(content.sky.is_some());
    // The map's own wind is what the weather's starts from.
    clock.weather.set_client_wind(clock.props.client_wind());
    let overcast_moved = clock.weather_tick();
    let fog_moved = clock.take_fog_moved();
    clock.day.load_images(renderer);
    // And while the hour goes on. Baked shade keeps the map's own sun.
    let turns = renderer.shadow_mode() == eden_render::shadow::settings::ShadowMode::Dynamic;
    clock.day.drive_clouds(&clock.weather.applied());
    let sky = content.sky.is_some() && crate::map_shot::sky_enabled();
    let own_light = clock.light.or(content.terrain_light);
    clock.day.shine(own_light.map(|light| light.sun_direction));
    let day_moved = clock.day.moved(turns, sky, clock.pause());
    renderer.set_shadow_reach(clock.day.shadows.reach(orbit.focus()));
    if let Err(error) = renderer.set_soft_shadows(clock.day.shadows.soft()) {
        tracing::warn!(%error, "the shadows' edges were not changed");
    }
    let mut water_light_moved = false;
    if haze_moved || light_moved || overcast_moved || fog_moved || day_moved {
        let water = apply_environment(content, clock, renderer);
        // The water's colours follow (below).
        water_light_moved = clock.weather.set_water_light(water);
        clock.day.dim_sprites(clock.light.or(content.terrain_light));
    }
    // The shadows go on between two of those.
    if let Some(travel) = clock.day.sun() {
        renderer.set_sun_direction(travel);
    }
    let weather = clock.weather.applied();
    // The rim's haze is the ground's: the zone's, at this hour, under the
    // overcast (the identity without either).
    let own = sky_frame.as_ref().map(|frame| frame.haze_color);
    let rim = haze.map(|(colour, _)| colour).or(own).map(|colour| {
        eden_client::weather::overcast::haze_colour(&weather, clock.day.haze(colour))
    });
    let day_sky = clock.day.sky(&weather, rim.unwrap_or_default());
    if let Err(error) = renderer.set_day_sky(day_sky) {
        tracing::warn!(%error, "the day's sky was not built");
    }
    // The clouds turn and the sheet drifts (`SkyScroll`),
    // at the volumes' blended rates and shell scale (`MapSky::sky_at`).
    let [fx, fy, _] = orbit.focus();
    let blend = content.sky.as_ref().map(|sky| sky.sky_at([fx, fy]));
    let rates = content.sky.as_ref().map_or(([0.0; 2], 0.0), |sky| {
        (
            blend.map_or([0.0; 2], |b| b.cloud_scroll_rates),
            sky.cloud_zones.scroll_rate(&sky.clouds_at([fx, fy])),
        )
    });
    // The sheet scrolls toward the weather's heading while it
    // shows one; none → the map's own direction, the same call as before.
    let client_dir = clock.props.wind_direction();
    let sheet_dir = clock
        .weather
        .wind()
        .map_or(client_dir, |w| w.sheet_dir(client_dir));
    let scroll = clock.sky_scroll(rates, sheet_dir);
    // The selected skies' textures and the blended sun.
    let sky_weight = match (content.sky.as_ref(), blend.as_ref()) {
        (Some(sky), Some(blend)) => {
            crate::sky_select::apply(sky, blend, &mut clock.sky_select, renderer)
        }
        _ => 1.0,
    };
    let sky_zoned = |frame: &mut eden_render::sky::SkyFrame| {
        frame.haze_color = rim.unwrap_or(frame.haze_color);
        frame.cloud_scroll = scroll.shell_phase();
        frame.cloud_scroll_2 = scroll.shell_phase_2();
        frame.sky_weight = sky_weight;
        if let Some(blend) = blend {
            frame.haze_scale = blend.haze_scale;
            frame.cloud_shell_scale = blend.cloud_shell_scale;
        }
        // The dome and the cloud shell deeper in the haze (the
        // identity at no overcast).
        frame.haze_scale =
            eden_client::weather::overcast::sky_haze_scale(&weather, frame.haze_scale);
    };
    if let Some(frame) = sky_frame.as_mut() {
        sky_zoned(frame);
    }
    let pose = eden_render::ScenePose {
        eye: orbit.eye(),
        target: orbit.focus(),
    };
    // `pose.eye`, not a second reading of the orbit: one camera per frame
    // reaches every pass.
    renderer.set_terrain_view(
        eden_render::terrain::pass::CameraRelative::new(view_proj, pose.eye),
        MAP_TERRAIN_OPTIONS,
    );
    // The sky takes the SAME matrix as the terrain, which is what makes the
    // horizon meet the ground.
    if let Some(sky_frame) = sky_frame {
        renderer.set_sky_view(sky_frame);
        renderer.set_cloud_sheet_view(crate::map_frame::sheet_frames(
            sky_frame.view_proj,
            (pose.eye, scroll.sheet(), [fx, fy]),
            content.sky.as_ref(),
        ));
    }
    work::part("weather, day and sky");
    // The horizon cull's sea: minus the sea level (the still plane).
    let mut sea = NO_WATER_SEA;
    // The surface the characters wade in (`agent_view::api::set_water`).
    let mut wading = None;
    // The water takes the same matrix and the eye beside it: `water.vert` makes
    // every vertex camera-relative itself and the fragment stage adds the eye
    // back to reach the world space its pattern UV is computed in.
    if let Some((global, _)) = content.water.as_ref() {
        // The environment volumes' water at the look-at point (map 289960: the
        // canyon's zone selects a brown record the defaults do not).
        let zoned = zone_water(global, orbit, clock, renderer, water_light_moved);
        // Unzoned, the pass holds the defaults' colours (`upload_map`).
        if zoned.is_none() && water_light_moved {
            set_water_colours(
                renderer,
                (global.pattern, global.absorption),
                clock.weather.water_light(),
            );
        }
        // The record that draws this frame: the volumes' blend, else the
        // defaults' own -- none where it draws nothing (the draw gate,
        // `map_content::water::surface`).
        let drawn = match zoned.as_ref() {
            Some(blend) => blend.as_ref(),
            None => global.drawn.then_some(global),
        };
        if let Some(water) = drawn {
            sea = -water.base_height;
            let (time, plane_z) = clock.water(water.base_height, water.bob_amplitude);
            let noise_frame = clock.water_noise(water);
            wading = Some((plane_z, water.mode));
            renderer.set_water_view(eden_render::water::WaterFrame {
                view_proj,
                camera: pose.eye,
                plane_z,
                flow: water.flow,
                time,
                pattern_scroll_speed: water.pattern_scroll_speed,
                pattern_uv_scale: water.pattern_uv_scale,
                fresnel_const: water.fresnel_const,
                perturb_uv_scale: water.perturb_uv_scale,
                perturb_scroll_speed: water.perturb_scroll_speed,
                bump_env_scale: water.bump_env_scale,
                technique: f32::from(water.technique as u8),
                noise_frame,
            });
            // Day and Night's, over the client's.
            let sun = clock
                .light
                .or(content.terrain_light)
                .map_or([0.0, 0.0, 1.0], |light| light.sun_direction);
            let walks = crate::agent_view::api::player_walks(content);
            let day = clock.day.water(&weather, sun, f64::from(time), walks);
            if let Err(error) = renderer.set_day_water(day) {
                tracing::warn!(%error, "the day's water was not built");
            }
            // The mirrored camera's sky, for the planar reflection.
            let mirror = water
                .reflected
                .then(|| {
                    crate::map_frame::mirrored_sky_view(
                        orbit,
                        aspect,
                        fov_y,
                        content.sky.as_ref(),
                        plane_z,
                    )
                })
                .flatten()
                .map(|mut frame| {
                    sky_zoned(&mut frame);
                    frame
                });
            aim_reflection(
                renderer,
                (water, plane_z),
                pose,
                mirror,
                clock.reflect_agents,
            );
        } else {
            // The blend at the look-at point draws nothing: no surface and
            // no reflection this frame.
            renderer.hide_water();
        }
    }
    work::part("water");
    crate::agent_view::api::set_water(Some(content), wading);
    // The occlusion map while the weather falls or lies
    // (none, at no cost, while off), and what it last read back.
    if let Err(error) = renderer.set_occlusion(clock.weather.wants_occlusion()) {
        tracing::warn!(%error, "the weather's occlusion map was not built");
    }
    // The weather's levels on surfaces (written while the map is kept).
    // With the sky the wet surfaces mirror (only while a map is
    // kept: `wants_occlusion`).
    // The occlusion maps look straight down (no lean
    // along the fall), so a shelter stays put as the wind turns.
    let mut terms = clock.weather.surface_terms();
    if clock.weather.wants_occlusion() {
        let sky = content.sky.as_ref();
        terms.sky = sky
            .and_then(|sky| clock.weather.mirrored_sky(sky, blend.as_ref()))
            .map(|rows| clock.day.mirrored_sky(&weather, rows));
    }
    // The rain's rings on the water (0, and no rewrite, while dry);
    // a falling snow's too (`MapWeather::water_rings`).
    if let Err(error) = renderer.set_water_rain(clock.weather.water_rings()) {
        tracing::warn!(%error, "the rain on the water was not set");
    }
    renderer.set_surface_terms(terms);
    // A texture pack list change, a little each frame.
    crate::mod_swap::pump(&mut clock.mod_swap, content.file_id, renderer);
    // The air's fog over the ground at the focus (none, and no pass,
    // while off or for a condition without one). Else Kamadan whites
    // out: the base is the GROUND under the focus, the
    // heightmap the agents stand on (`agent_view::api::terrain_altitude`), not the
    // focus itself, which a free camera can hold thousands of units over the
    // ground (the headless default cameras: ~4000 at Kamadan). With no
    // heightmap there, the focus as before. In game the focus is the player, on
    // that ground, so this moves nothing there. A plain viewer (no agent set)
    // reads the map's own heightfield.
    let [focus_x, focus_y, focus_z] = orbit.focus();
    let base_z = content
        .agents
        .fog_ground([focus_x, focus_y])
        .unwrap_or(focus_z);
    if let Err(error) = renderer.set_air_fog(clock.weather.fog_terms(base_z)) {
        tracing::warn!(%error, "the weather's fog pass was not built");
    }
    let occlusion = renderer.occlusion_heights();
    if let Some(scene) = renderer.world_scene() {
        scene.set_pose(Some(pose));
        // The props take the viewport's field of view with the terrain's.
        scene.set_fov_y_radians(fov_y);
        // The rain or snow (nothing while none falls).
        clock.weather.draw_precipitation(
            (
                content.file_id,
                crate::agent_view::api::map_pick(Some(content)),
                &occlusion,
            ),
            scene,
            crate::map_weather::precip_draw::PrecipView {
                pose,
                aspect,
                fov_y,
            },
            clock.day.dim(),
        );
        // The visibility pass from the camera eye.
        let footprint = super::vis::footprint(orbit, (aspect, fov_y));
        super::vis::cull(content, clock, scene, (pose.eye, sea, &footprint));
        work::part("weather's surfaces and culling");
        // The foliage sway in the weather's wind (none while
        // it shows nothing: today's constant sway).
        scene.set_sway_wind(clock.weather.wind().map(|w| {
            let sway = w.sway();
            eden_render::scene::sway::SwayWind {
                rate: sway.rate,
                amplitude_scale: sway.amplitude_scale,
            }
        }));
        // Moving and billboard props, then agents, against this frame's camera.
        crate::agent_view::animate(clock, content, scene, orbit, viewport);
        // The fires it found burning, in the light of the hour.
        let sun = eden_client::weather::overcast::sun_scale(&clock.weather.applied());
        if let Err(error) = renderer.set_point_lights(crate::day_lights::of_frame(clock, sun)) {
            tracing::warn!(%error, "the light of fires was not set");
        }
    }
    crate::agent_view::selection::rings(content, renderer);
    crate::agent_view::selection::footprints(content, renderer, [pose.eye[0], pose.eye[1]]);
    // The post-process advance over the map's post
    // block, the player's death and a cinematic driving the override
    // (`crate::death_tint`).
    let frame = clock.death.frame(
        content.file_id,
        crate::agent_view::api::player_death(content),
        content.post,
    );
    crate::death_tint::draw(frame, renderer);
}

#[cfg(test)]
mod tests {
    use super::reflected_classes;

    /// The water render's model gates: nothing at detail 1, agents on
    /// `flags & 1`, props and foliage on `flags & 2`, all at detail 3; the agents' gate
    /// drops their class only. **Fails if** foliage leaves the props gate or
    /// agents ride it.
    #[test]
    fn the_reflection_classes_follow_detail_and_reflect_flags() {
        let on = true;
        assert!(!reflected_classes(0b111, 1, on).any());
        let agents_only = reflected_classes(0b001, 2, on);
        assert!(agents_only.agents && !agents_only.props && !agents_only.foliage);
        let props_only = reflected_classes(0b010, 2, on);
        assert!(props_only.props && props_only.foliage && !props_only.agents);
        assert_eq!(reflected_classes(0, 3, on), eden_render::Reflected::ALL);
        let gated = reflected_classes(0, 3, false);
        assert!(gated.props && gated.foliage && !gated.agents);
    }

    /// The water takes the overcast's light as a flat ground does:
    /// darker in every channel under a full overcast, by the ground's own
    /// ratio; a dust tint moves its channels apart; no weather leaves the
    /// colours bit for bit.
    ///
    /// Fails on water whose colours never take the light.
    #[test]
    #[allow(clippy::float_cmp, reason = "the alpha is copied, not computed")]
    fn the_water_takes_the_weathers_light_as_the_ground_does() {
        use eden_client::weather::{LightTint, WeatherFrame, overcast};
        let zone = eden_client::map_content::sky::MapTerrainLight {
            sun_bgr: [200, 220, 240],
            sun_intensity: 0.8,
            ambient_bgr: [120, 110, 100],
            ambient_intensity: 0.6,
            sun_direction: [0.6, 0.0, 0.8],
        };
        let grey = WeatherFrame {
            overcast: 1.0,
            ..WeatherFrame::CLEAR
        };
        let light = super::water_light(zone, overcast::light(&grey, zone));
        assert!(light.iter().all(|&c| c > 0.0 && c < 0.9), "{light:?}");
        let pattern = [0.5, 0.6, 0.7, 0.4];
        let dark = super::weathered_water_colour(pattern, Some(light));
        assert!(dark[0] < pattern[0] && dark[1] < pattern[1] && dark[2] < pattern[2]);
        assert!(dark[3] == pattern[3], "alpha is kept");

        let dust = WeatherFrame {
            light_tint: Some(LightTint {
                rgb: [0.9, 0.6, 0.3],
                amount: 1.0,
            }),
            ..WeatherFrame::CLEAR
        };
        let tinted = super::water_light(zone, overcast::light(&dust, zone));
        assert!(
            tinted[0] > tinted[2],
            "the tint warms the water: {tinted:?}"
        );

        let same = super::weathered_water_colour(pattern, None);
        assert_eq!(same.map(f32::to_bits), pattern.map(f32::to_bits));
        assert_eq!(super::water_light(zone, zone), [1.0; 3]);
    }
}

/// Lends `home` to `mapper` (into `slot`) for `work`, then takes it back
/// through `finish` with what `work` added, whether `work` passes or fails:
/// a failed late upload does not lose what `home` held.
fn lend<M, U: Default, T, E>(
    home: &mut U,
    mapper: &mut M,
    slot: fn(&mut M) -> &mut U,
    finish: fn(&mut U) -> U,
    work: impl FnOnce(&mut M) -> Result<T, E>,
) -> Result<T, E> {
    *slot(mapper) = std::mem::take(home);
    let out = work(mapper);
    *home = finish(slot(mapper));
    out
}

#[cfg(test)]
mod lend_tests {
    use super::lend;

    /// A failing `work` still gives the lent value back, with what it added
    /// before failing. **Fails if** a failure drops the lent value.
    #[test]
    fn a_failed_load_gives_the_lent_parts_back() {
        let mut home = vec![1, 2];
        let mut mapper = (Vec::new(), 0);
        let failed: Result<(), &str> = lend(
            &mut home,
            &mut mapper,
            |m| &mut m.0,
            std::mem::take,
            |m| {
                m.0.push(3);
                Err("upload failed")
            },
        );
        assert_eq!(failed, Err("upload failed"));
        assert_eq!(home, [1, 2, 3]);
        let passed: Result<u8, ()> = lend(
            &mut home,
            &mut mapper,
            |m| &mut m.0,
            std::mem::take,
            |_| Ok(7),
        );
        assert_eq!((passed, home.len()), (Ok(7), 3));
    }
}
