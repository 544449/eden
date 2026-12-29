//! One map decoded into everything the viewer draws ([`MapContent`]): the
//! terrain bake and its tiles, the sky, the lighting, the agents, and the
//! framing boxes, loaded in order and reported step by step.

use std::sync::Arc;

use crate::agent_view;
use crate::map_load::parts::{load_map_foliage, load_map_props, load_map_water};
use eden_session::session_world;

use crate::exit_log;

use eden_base::run_env::MAP_PATCH_CELLS;

use eden_base::load_clock;

use eden_base::report;

/// Everything the viewer needs for one map, decoded before the window opens.
///
/// It is a value rather than a step: a viewer loads on selection, from a chain
/// held open, exactly as `PregameLoader` serves a card click inside the frame.
pub struct MapContent {
    pub file_id: u32,
    /// What the next map of the same file may share of this one, beside the
    /// fields' own `Arc`s ([`MapContent::decoded`]).
    pub reuse: ReuseKey,
    /// Every tile texture of the ground decoded.
    pub ground_whole: bool,
    pub terrain: Arc<eden_render::terrain::TerrainMesh>,
    pub tiles: Arc<Vec<eden_render::terrain::pass::TileLevels>>,
    pub props: Arc<eden_client::map_content::geometry::MapProps>,
    /// The map's **generated** foliage at mip ≥ 1, baked into world space.
    ///
    /// **Not a subset of `props` and not authored anywhere.** Foliage is
    /// `baseId 3`: the file carries zone polygons, per-layer densities and one
    /// seed byte per zone, and every plant is generated at load.
    /// `eden_client::map_content::foliage` is that generator and `map_content::foliage::draw`
    /// resolves each placement to a model and bakes it.
    ///
    /// Empty is ordinary — an interior authors no zones, and a map whose every
    /// layer is mip 0 has only grass, which is a different renderer.
    pub foliage: Arc<eden_client::map_content::foliage::draw::MapFoliage>,
    /// `foliage` is empty because it loads after the map shows
    /// (`map_view::load`).
    pub foliage_later: bool,
    /// The map's sky, or `None`.
    ///
    /// **`None` is ordinary.** An interior has a ground and no sky, and
    /// `MapLoader::sky` says so with an `Option` rather than an error; the
    /// viewer draws the map and leaves the clear colour where the shell would
    /// be, which is what the client does on an interior.
    pub sky: Option<eden_client::map_content::sky::MapSky>,
    /// The map's own terrain light, already reduced to the client's two
    /// material constants.
    ///
    /// **Built here, in the composition root, and that is forced rather than
    /// chosen.** `eden-client` decodes the five scalars and does not depend on
    /// `eden-render`, so `eden_render::light::terrain_light` can only be
    /// called somewhere that names both crates. This is the same join
    /// `bake_terrain` performs for the mesh.
    ///
    /// `TerrainLight::UNLIT` when the environment would not decode -- white,
    /// so the tiles reach the screen at their own colour rather than black.
    /// The map's own terrain light **and its fog**, reduced to the four
    /// `vec4`s the terrain shaders read.
    ///
    /// **The fog colour is the SAME `MapSky::haze_color` the sky shell is
    /// given** — see the `set_sky_view` call, which passes the identical
    /// field. The client guarantees the horizon has no seam by construction, and two
    /// sources for that one colour are the highest-risk detail in the port.
    pub env: eden_render::light::TerrainEnv,
    /// The baked terrain plate `env` places, or `None` when it would not bake
    /// (`map_frame::terrain_plate`).
    pub lightmap: Option<Arc<eden_render::terrain::lightmap::LightmapArray>>,
    /// The terrain shiny pass, `None` on a map without one.
    pub shiny: Option<Arc<eden_render::terrain::shiny::TerrainShinyDesc>>,
    /// The prop and foliage light: `env`'s sun and ambient plus the map's
    /// `LITE` lamps (`eden_render::map_light`).
    pub lighting: eden_render::map_light::MapLighting,
    /// The map's `MapTerrain::halves_shader_light`.
    pub halves_shader_light: bool,
    /// The map light's sun intensity, `None` when its environment will not
    /// decode.
    pub sun_intensity: Option<f32>,
    /// The map light (the map's environment light) the agents'
    /// shadows take their colour and slant from (`agent_view::agent_shadows`).
    pub terrain_light: Option<eden_client::map_content::sky::MapTerrainLight>,
    /// The environment volumes' light, re-blended at the look-at point every
    /// frame (`map_view::upload::aim_map`); `None` when no volume moves it.
    pub light_zones: Option<eden_client::map_content::sky::LightZones>,
    /// The client's full-frame post quad for this map
    /// (`eden_client::map_content::sky::MapPost`), or `None` when the environment
    /// would not decode -- then no quad, and the report says so.
    pub post: Option<eden_client::map_content::sky::MapPost>,
    /// The map's water and the disc to draw it on, or `None`.
    ///
    /// `None` is ordinary and common: most maps author no water, and
    /// `map_content::water::is_drawn` refuses the ones whose record cannot change a
    /// pixel. The disc is built here rather than in the frame loop because it
    /// is the same 385 vertices on every map — the client builds it once at
    /// load and never touches its vertices again.
    pub water: Option<(
        eden_client::map_content::water::MapWater,
        eden_render::water::disc::WaterDisc,
    )>,
    /// The union of the ground's box and every prop's, in game world space.
    ///
    /// **Computed here rather than asked of `Scene`**, and that is forced: the
    /// ground is drawn by the terrain pass and never enters `Scene`, so
    /// `Scene::union_bounds` sees props alone. A near/far pair fitted to the
    /// props would clip the ground it stands on.
    pub bounds: ([f32; 3], [f32; 3]),
    /// The box the **frustum** is fitted to: [`MapContent::bounds`] plus the
    /// water disc.
    ///
    /// # Why the water is in this one and the sky is in neither
    ///
    /// Both are enormous — 33,941 in radius — and the two are in opposite
    /// cases because of what their vertex shaders do with `z`.
    ///
    /// The **sky** writes `z == w`, so it lands on whatever the far plane is
    /// and is never clipped by it. Putting it in a box would push `far` past
    /// the whole map for nothing, and re-create the depth squeeze.
    ///
    /// The **water** is ordinary geometry at a real depth, so a far plane
    /// fitted to the map alone cuts the ocean off in a circle. A 256×256-cell
    /// map is ±12,288 across and the disc reaches ±33,941, so nearly two thirds
    /// of it would be beyond `far`.
    ///
    /// **Both passes must derive their pair from the SAME box**, so `aim` fits
    /// `near`/`far` to this, and `MapView::load_content` declares it to `Scene`
    /// under `Subject::Environment` so `Scene`'s own private derivation sees it
    /// too. A box in one and not the other is two depth mappings on one buffer.
    pub depth: ([f32; 3], [f32; 3]),
    /// The replay's spawn point for this leg, standing on this map's ground.
    ///
    /// `Some` only on a replay leg, and only where the spawn falls inside the
    /// heightfield: a camera is not placed on a height nobody sampled. `None`
    /// opens the map framed on its own bounds, which is what a click in the
    /// map list gets.
    pub spawn: Option<[f32; 3]>,
    pub agents: crate::agent_view::MapAgents,
    /// The terrain horizon cull's per-map state, before any sweep
    /// (`map_view::vis`; each [`MapClock`](super::clock::MapClock) sweeps its own copy).
    pub vis: eden_client::map_content::vis::MapVis,
}

/// Loads the map's sky and says what came back.
///
/// `None` is ordinary: an interior has a ground and no sky, and
/// `MapLoader::sky` says so with an `Option` rather than an error.
fn load_map_sky(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
) -> Option<eden_client::map_content::sky::MapSky> {
    let sky = loader.sky(file_id);
    match sky.as_ref() {
        Some(sky) => report(&format_args!(
            "map {file_id}: sky shell radius {}, haze {:?}, ramp {}, cloud {}",
            sky.radius,
            sky.haze_color,
            sky.ramp
                .as_ref()
                .map_or("none".to_owned(), |t| format!("{}x{}", t.width, t.height)),
            sky.cloud
                .as_ref()
                .map_or("none".to_owned(), |t| format!("{}x{}", t.width, t.height)),
        )),
        None => report(&format_args!(
            "map {file_id}: no sky -- an interior, or an environment chunk that would \
             not decode. The map draws without one"
        )),
    }
    sky
}

/// The map's terrain light and fog, as the one value the shaders read.
///
/// **The fog and the sky take ONE colour.** A map with no sky record still has
/// a haze record, but `MapSky` is where the decoded pair lives, so a map with
/// no sky draws unfogged here -- the same divergence, and the same shape, as
/// its sky not drawing. Two sources for that one colour are
/// the highest-risk detail in the port: the shell's bottom rim IS this colour,
/// so a second source shows a seam at the horizon immediately.
fn terrain_environment(
    file_id: u32,
    light: eden_render::light::TerrainLight,
    sky: Option<&eden_client::map_content::sky::MapSky>,
    mod2x: bool,
) -> eden_render::light::TerrainEnv {
    // **The fog and the sky take ONE colour.** A map with no sky record still
    // has a haze record, but `MapSky` is where the decoded pair lives, so a
    // map with no sky draws unfogged here -- the same divergence, and the same
    // shape, as its sky not drawing. The choice itself is
    // `map_frame::fog_environment`; this reports it.
    match sky {
        None => report(&format_args!(
            "map {file_id}: no sky record, so no fog either -- the ground \
             draws to the far plane at full strength"
        )),
        Some(sky) => report(&format_args!(
            "map {file_id}: fog params {:?}, colour {:?}",
            sky.fog_params, sky.haze_color
        )),
    }
    // The latch is reported either way, because "this map is not doubled" is the
    // interesting half: a map the client doubles and Eden does not is drawn HALF AS
    // BRIGHT, and the only place that is visible is this line.
    report(&format_args!(
        "map {file_id}: mod2x lighting {} (map flag 0x20)",
        if mod2x { "ON, x2" } else { "off, x1" }
    ));
    eden_mapdraw::map_frame::fog_environment(light, sky, mod2x)
}

/// The map light for props and foliage: the ground's own sun and ambient
/// (one source, `env`) plus the placed lamps, reported; and the characters'
/// fill off the sun's intensity. `doubles_models` as the map's level has it.
fn map_lighting(
    file_id: u32,
    (env, doubles_models): (&eden_render::light::TerrainEnv, bool),
    (loader, anchor): (
        &eden_client::map_content::geometry::MapLoader,
        Option<[f32; 2]>,
    ),
) -> eden_render::map_light::MapLighting {
    let sun_intensity = loader
        .terrain_light_at(file_id, anchor)
        .map_or(0.0, |light| light.sun_intensity);
    let points: Vec<_> = loader
        .point_lights(file_id)
        .into_iter()
        .map(|light| eden_render::light::OmniLight {
            position: light.position,
            colour: light.radiance,
            intensity: 1.0,
            far: light.far,
        })
        .collect();
    report(&format_args!(
        "map {file_id}: props lit by the map sun + ambient, no fill (characters take the zone-0 fill); {} LITE lamps, up to 7 per draw over its box",
        points.len()
    ));
    eden_render::map_light::MapLighting::from_env(env, points)
        .doubling_models(doubles_models)
        .with_character_fill(sun_intensity)
}

/// The prop rig: the map's.
pub fn prop_rig(lighting: &eden_render::map_light::MapLighting) -> eden_render::light::LightRig {
    lighting.rig()
}

/// An axis-aligned box in game world space, as `(min, max)`.
type Box3 = ([f32; 3], [f32; 3]);

/// The two boxes `MapContent` carries: what the opening camera FRAMES, and what
/// the frustum must CONTAIN.
///
/// **They are different questions and merging them is a bug in both
/// directions.** Foliage joins the framing box because it stands on the ground
/// and a camera fitted to the ground alone clips the canopy. The water disc
/// joins only the frustum box: it is 67,882 units across, so framing it would
/// open every map zoomed out to an empty ocean -- while leaving it out of the
/// frustum cuts the ocean off in a visible circle at `far`.
///
/// **The sky is in neither.** `shaders/sky.vert` writes `z == w`, so the shell
/// lands exactly on whatever the far plane is and is never clipped by it at any
/// distance; a box containing its 33,941-unit radius would push `far` past the
/// whole map and compress every prop's depth against the ground it stands on.
fn framing_and_frustum_boxes(
    terrain: Box3,
    props: Option<Box3>,
    foliage: Option<Box3>,
    water: Option<Box3>,
) -> (Box3, Box3) {
    let (mut min, mut max) = terrain;
    for (bmin, bmax) in [props, foliage].into_iter().flatten() {
        merge_box(&mut min, &mut max, bmin, bmax);
    }
    let (mut depth_min, mut depth_max) = (min, max);
    if let Some((wmin, wmax)) = water {
        merge_box(&mut depth_min, &mut depth_max, wmin, wmax);
    }
    ((min, max), (depth_min, depth_max))
}

/// Grows `min`/`max` to contain `other_min`/`other_max`, axis by axis.
///
/// Three subjects merge into the framing box -- props, foliage and the water
/// disc -- and writing the loop three times is how one of them silently gets a
/// different one.
fn merge_box(min: &mut [f32; 3], max: &mut [f32; 3], other_min: [f32; 3], other_max: [f32; 3]) {
    for axis in 0..3 {
        if let (Some(lo), Some(hi)) = (min.get_mut(axis), max.get_mut(axis)) {
            *lo = lo.min(other_min.get(axis).copied().unwrap_or(*lo));
            *hi = hi.max(other_max.get(axis).copied().unwrap_or(*hi));
        }
    }
}

/// Decodes one map into everything the window draws.
/// `spawn` is the replay's spawn point for this leg, when the map is being
/// opened by a replay rather than by a click.
pub fn load_map_content(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
    surfaces: &eden_client::map_content::textures::SurfaceLoader,
    foliage_chain: &eden_client::map_content::foliage::draw::FoliageLoader,
    spawn: Option<(f32, f32)>,
) -> Option<MapContent> {
    let progress = eden_client::load_progress::LoadProgress::new();
    load_map_content_with(
        file_id,
        loader,
        surfaces,
        Some(foliage_chain),
        spawn,
        MapAgentsFrom::viewer(),
        &progress,
    )
}

/// Whose agents a map load draws.
#[derive(Clone, Debug)]
pub enum MapAgentsFrom {
    /// The viewer's own: `EDEN_AGENTS`'s synthetic set or a click set
    /// (`agent_view::offline_set::load`).
    Viewer,
    /// [`Self::Viewer`] in the offline flow (`EDEN_FLOW=mock`): the mock
    /// party's heroes stand by the set's player under their party ids
    /// (`mock_hero_stands`), so the party window's bars name agents that are
    /// drawn and select through the normal path. Demo data only.
    MockParty,
    /// The session's world, as the flow's worker builds it
    /// (`agent_view::offline_set::load_session`).
    Session(session_world::SessionWorld),
    /// The explorer's Effect viewer stage: no agents, the dummy at this
    /// ground point, else at the spawn (`agent_view::offline_set::load_stage`).
    Stage(Option<[f32; 2]>),
}

impl MapAgentsFrom {
    /// A session's map: its `world`, unless `synthetic` (`EDEN_AGENTS` is
    /// set): the viewer's set then, whose local player walks — the session's
    /// own player is not wired yet (`Pending`) — with the mock party
    /// beside it in the offline flow (`mock`).
    pub fn session(world: session_world::SessionWorld, synthetic: bool, mock: bool) -> Self {
        match (synthetic, mock) {
            (true, true) => Self::MockParty,
            (true, false) => Self::Viewer,
            (false, _) => Self::Session(world),
        }
    }

    /// [`Self::Viewer`], or the Effect viewer's stage at the spawn when
    /// `EDEN_EFFECT` asks for a play and `EDEN_AGENTS` does not.
    pub fn viewer() -> Self {
        let effect = std::env::var_os(agent_view::viewer_play::EFFECT_ENV).is_some();
        if effect && !Self::synthetic_requested() {
            Self::Stage(None)
        } else {
            Self::Viewer
        }
    }

    /// Whether `EDEN_AGENTS` asks for the viewer's synthetic set.
    pub fn synthetic_requested() -> bool {
        std::env::var_os(agent_view::offline_set::AGENTS_ENV).is_some()
    }

    /// The agents on `file_id`'s map (`spawn`: the viewer's set walks about
    /// it).
    fn load(
        self,
        file_id: u32,
        terrain: &eden_client::map_content::geometry::MapTerrain,
        spawn: Option<[f32; 3]>,
        loader: &eden_client::map_content::geometry::MapLoader,
    ) -> agent_view::MapAgents {
        match self {
            Self::Viewer => agent_view::offline_set::load(file_id, terrain, spawn, loader, &[]),
            Self::MockParty => {
                let party = eden_client::session::flow::mock::mock_hero_stands();
                agent_view::offline_set::load(file_id, terrain, spawn, loader, &party)
            }
            Self::Session(world) => {
                agent_view::offline_set::load_session(file_id, terrain, loader, world)
            }
            Self::Stage(at) => {
                agent_view::offline_set::load_stage(file_id, terrain, loader, at, spawn)
            }
        }
    }
}

/// The step a map load failed at, for the log line that names
/// it ([`map_load_failed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapLoadStep {
    /// The map file: missing from the archive, unreadable or no terrain.
    MapFile,
    /// The terrain mesh bake.
    Terrain,
    /// The terrain's texture tiles.
    TerrainTextures,
}

impl MapLoadStep {
    /// The step as the log line names it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::MapFile => "the map file",
            Self::Terrain => "the terrain",
            Self::TerrainTextures => "the terrain textures",
        }
    }
}

/// A map load that failed at `step`: one line naming the map and the step,
/// to the console and to the exit log (runs keep no console).
/// The client's map load goes on with a default map: it never keeps the
/// previous one.
fn map_load_failed<T>(file_id: u32, step: MapLoadStep) -> Option<T> {
    let line = format!(
        "map {file_id}: the load failed at {}; the previous map is not kept",
        step.name()
    );
    report(&format_args!("{line}"));
    exit_log::record(&format_args!("{line}"));
    None
}

/// [`load_map_content`], reporting each stage into `progress` and returning
/// `None` early once `progress` is cancelled -- a superseded load in the map
/// window, whose result nobody will look at. `agents`: whose agents it draws.
/// `foliage_chain` `None`: no foliage now (the window loads it after the map
/// shows, `map_view::load`).
pub fn load_map_content_with(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
    surfaces: &eden_client::map_content::textures::SurfaceLoader,
    foliage_chain: Option<&eden_client::map_content::foliage::draw::FoliageLoader>,
    spawn: Option<(f32, f32)>,
    agents: MapAgentsFrom,
    progress: &eden_client::load_progress::LoadProgress,
) -> Option<MapContent> {
    load_map_content_from(
        (file_id, None),
        loader,
        surfaces,
        foliage_chain,
        spawn,
        agents,
        progress,
    )
}

/// [`load_map_content_with`] over what the shown map of the same file decoded
/// (`shown`, dropped if it is another file's or stale): its ground, props and
/// foliage are shared, and only what an instance changes (the light at its
/// spawn, the sky, the water, the agents) is loaded.
#[allow(clippy::too_many_lines, reason = "one map load, step by step")]
pub fn load_map_content_from(
    (file_id, shown): (u32, Option<DecodedMap>),
    loader: &eden_client::map_content::geometry::MapLoader,
    surfaces: &eden_client::map_content::textures::SurfaceLoader,
    foliage_chain: Option<&eden_client::map_content::foliage::draw::FoliageLoader>,
    spawn: Option<(f32, f32)>,
    agents: MapAgentsFrom,
    progress: &eden_client::load_progress::LoadProgress,
) -> Option<MapContent> {
    use eden_client::load_progress::LoadStage;
    // A load starts from the file's own environment.
    eden_client::map_content::sky::clear_env_fades(file_id);
    // Read before the first decode: a change during the load makes it stale.
    let reuse = ReuseKey::now(file_id);
    let shown = shown.filter(|shown| shown.key == reuse);
    let mut timing = load_clock::LoadClock::start();
    let map = loader.map(file_id);
    let outcome = map.outcome();
    report(&format_args!(
        "map {file_id}: source={} container_type={:?} chunks={} cells={}x{} \
         tile_types={} placement={} skipped={:?}",
        loader.source_name(),
        outcome.container_type,
        outcome.chunks,
        outcome.cells_x,
        outcome.cells_y,
        outcome.tile_types,
        outcome.placement.as_str(),
        outcome.skipped,
    ));
    let Some(terrain) = map.terrain() else {
        return map_load_failed(file_id, MapLoadStep::MapFile);
    };
    timing.lap("map file");
    let (min_height, max_height) = terrain.height_range();
    report(&format_args!(
        "map {file_id}: {} grid vertices, stored heights {min_height} .. {max_height} \
         (world up is -Z, so the FIRST of those is the higher ground)",
        terrain.heights().len()
    ));
    let spawn = spawn.and_then(|spawn| spawn_ground(file_id, terrain, spawn));

    // The agents' loader, their navmesh and the pick, on a thread of its own
    // beside the ground and the props: it was the longest step after them, and
    // needs neither.
    let (ground, props, foliage, foliage_later, agents) = std::thread::scope(|scope| {
        let kept = agents.clone();
        let agents = std::thread::Builder::new()
            .name("agents-decode".into())
            .spawn_scoped(scope, move || agents.load(file_id, terrain, spawn, loader))
            .map_err(|_| kept);
        progress.begin(LoadStage::Ground, 0);
        let ground = if let Some(ground) = shown.as_ref().and_then(|shown| shown.ground.clone()) {
            report(&format_args!(
                "map {file_id}: the ground is the shown map's, decoded once"
            ));
            ground
        } else {
            load_ground(file_id, surfaces, terrain)?
        };
        timing.lap("terrain bake");
        if progress.is_cancelled() {
            return None;
        }
        // The foliage decodes on a thread of its own
        // beside the props (they share only the asset sources and the progress
        // word, both shared already); its lap is the wait after the props.
        let (held_props, held_foliage) =
            shown.map_or((None, None), |shown| (shown.props, shown.foliage));
        if held_props.is_some() {
            report(&format_args!(
                "map {file_id}: the props are the shown map's, decoded once{}",
                if held_foliage.is_some() {
                    ", and its foliage"
                } else {
                    ""
                }
            ));
        }
        let foliage_later = foliage_chain.is_none() && held_foliage.is_none();
        let chain = foliage_chain.filter(|_| held_foliage.is_none());
        let worker = chain.map(|chain| {
            std::thread::Builder::new()
                .name("foliage-decode".into())
                .spawn_scoped(scope, move || load_map_foliage(file_id, chain, progress))
                .map_err(|_| chain)
        });
        let props =
            held_props.unwrap_or_else(|| Arc::new(load_map_props(file_id, loader, progress)));
        timing.lap("props");
        let foliage = match worker {
            None => held_foliage.unwrap_or_default(),
            Some(Ok(handle)) => Arc::new(
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            ),
            // No thread: decoded here, after the props, as before.
            Some(Err(chain)) => Arc::new(load_map_foliage(file_id, chain, progress)),
        };
        timing.lap("foliage");
        let agents = match agents {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            // No thread: loaded here, after the props, as before.
            Err(agents) => agents.load(file_id, terrain, spawn, loader),
        };
        timing.lap("agents");
        Some((ground, props, foliage, foliage_later, agents))
    })?;
    if progress.is_cancelled() {
        return None;
    }
    progress.begin(LoadStage::Environment, 0);
    // The terrain light is loaded SEPARATELY from the sky and not off it: an
    // interior authors a light record and no sky record, so taking it from
    // `MapSky` would leave every interior unlit.
    let anchor = light_anchor(file_id, loader, spawn);
    let light = load_terrain_light(file_id, (loader, anchor));
    let mut sky = load_map_sky(file_id, loader);
    // The cloud sheets' terrain alpha cuts need the terrain beside them.
    if let Some(sky) = sky.as_mut() {
        sky.apply_terrain_cuts(terrain);
    }

    let env = terrain_environment(file_id, light, sky.as_ref(), terrain.mod2x());
    // The baked plate (`EDEN_SHADOWS=baked`) where the ground's load placed it.
    let env = ground
        .plate
        .as_ref()
        .map_or(env, |(_, placed)| env.with_lightmap_of(placed));
    let lighting = map_lighting(file_id, (&env, terrain.doubles_models()), (loader, anchor));
    let post = load_map_post(file_id, loader);

    let water = load_map_water(file_id, loader);
    timing.lap("environment + water");

    // **The sky's bounds are deliberately NOT merged into `min`/`max`.** The
    // shell is 33,941 units in radius, so a box containing it would push the
    // far plane past the whole map and compress every prop's depth against the
    // ground it stands on. It costs nothing to leave out because
    // `shaders/sky.vert` writes `z == w`: the shell lands exactly on whatever
    // the far plane is and is never clipped by it, at any distance. **Water is
    // the opposite case** -- see `MapContent::depth`.
    let ((mut min, mut max), (depth_min, depth_max)) = framing_and_frustum_boxes(
        ground.mesh.bounds(),
        (!props.is_empty()).then(|| props.bounds()),
        (!foliage.is_empty()).then(|| foliage.bounds()),
        water.as_ref().map(|(_, disc)| disc.bounds()),
    );
    // The opening camera frames the two models, not the map.
    if eden_client::map_content::geometry::model_view::ModelView::requested().is_some()
        && !props.is_empty()
    {
        (min, max) = props.bounds();
    }

    report(&format_args!(
        "map {file_id}: {} patches, {} triangles, {} tile slices; scene bounds \
         {min:?} .. {max:?}, frustum bounds {depth_min:?} .. {depth_max:?}",
        ground.mesh.patches().len(),
        ground.mesh.triangles(),
        ground.tiles.len(),
    ));
    report(&format_args!(
        "{}",
        timing.line(&format!("map {file_id} load (decode)"))
    ));

    Some(MapContent {
        file_id,
        reuse,
        ground_whole: ground.whole,
        terrain: ground.mesh,
        tiles: ground.tiles,
        props,
        foliage,
        foliage_later,
        sky,
        env,
        lightmap: ground.plate.map(|(plate, _)| plate),
        shiny: ground.shiny,
        lighting,
        halves_shader_light: terrain.halves_shader_light(),
        sun_intensity: loader
            .terrain_light_at(file_id, anchor)
            .map(|l| l.sun_intensity),
        terrain_light: loader.terrain_light_at(file_id, anchor),
        light_zones: loader
            .light_zones(file_id)
            .filter(eden_client::map_content::sky::LightZones::varies),
        post,
        water,
        bounds: (min, max),
        depth: (depth_min, depth_max),
        agents,
        spawn,
        vis: eden_client::map_content::vis::MapVis::new(
            eden_client::map_content::vis::VisTerrain::of(terrain),
        ),
    })
}

/// What a decode depends on besides the files: a map decoded under another key
/// is not shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReuseKey {
    file_id: u32,
    /// The texture packs' list (`texmod_hook::generation`).
    mods: u64,
    /// The options a decode may read (`switches::generation`).
    switches: u64,
}

impl ReuseKey {
    fn now(file_id: u32) -> Self {
        Self {
            file_id,
            mods: eden_client::texmod_hook::generation(),
            switches: eden_render::switches::generation(),
        }
    }
}

/// One map's ground, decoded: the same for every instance of its file.
#[derive(Debug, Clone)]
pub struct Ground {
    /// Every tile texture decoded.
    whole: bool,
    mesh: Arc<eden_render::terrain::TerrainMesh>,
    tiles: Arc<Vec<eden_render::terrain::pass::TileLevels>>,
    shiny: Option<Arc<eden_render::terrain::shiny::TerrainShinyDesc>>,
    /// The baked plate, and an environment holding its placement.
    plate: Option<(
        Arc<eden_render::terrain::lightmap::LightmapArray>,
        eden_render::light::TerrainEnv,
    )>,
}

/// What the next map may take from the shown one when both are the same file
/// ([`load_map_content_from`]): `None` for a piece some file was missing from,
/// which is then decoded again.
#[derive(Debug, Clone)]
pub struct DecodedMap {
    key: ReuseKey,
    ground: Option<Ground>,
    props: Option<Arc<eden_client::map_content::geometry::MapProps>>,
    foliage: Option<Arc<eden_client::map_content::foliage::draw::MapFoliage>>,
}

impl MapContent {
    /// This map's decoded files, for the next map if it is `file_id` too.
    pub fn decoded(&self, file_id: u32) -> Option<DecodedMap> {
        if self.file_id != file_id {
            return None;
        }
        let props = self.props.outcome().is_some_and(|props| {
            props.models_refused == 0 && props.textures_refused == 0 && props.skipped.is_none()
        });
        let foliage = self.foliage.outcome().is_some_and(|foliage| {
            foliage.models_refused == 0
                && foliage.textures_refused == 0
                && foliage.skipped.is_none()
        });
        Some(DecodedMap {
            key: self.reuse,
            ground: self.ground_whole.then(|| Ground {
                whole: true,
                mesh: Arc::clone(&self.terrain),
                tiles: Arc::clone(&self.tiles),
                shiny: self.shiny.clone(),
                plate: self.lightmap.clone().map(|plate| (plate, self.env)),
            }),
            props: props.then(|| Arc::clone(&self.props)),
            foliage: foliage.then(|| Arc::clone(&self.foliage)),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl DecodedMap {
    /// As decoded under an older texture pack list.
    pub fn stale(mut self) -> Self {
        self.key.mods = self.key.mods.wrapping_sub(1);
        self
    }
}

/// Decodes `file_id`'s ground; `None` (reported) when it has none to draw.
fn load_ground(
    file_id: u32,
    surfaces: &eden_client::map_content::textures::SurfaceLoader,
    terrain: &eden_client::map_content::geometry::MapTerrain,
) -> Option<Ground> {
    let surface = surfaces.surface(file_id);
    let Some(mesh) = bake_terrain(file_id, terrain, &surface) else {
        return map_load_failed(file_id, MapLoadStep::Terrain);
    };
    let Some(tiles) = bake_tiles(file_id, &surface) else {
        return map_load_failed(file_id, MapLoadStep::TerrainTextures);
    };
    // The client's additive cube gloss on the chunks it makes shiny.
    // `EDEN_TERRAIN_SHINY=0` drops it for the A/B (default ON).
    let shiny_on = eden_render::switches::on("EDEN_TERRAIN_SHINY");
    let shiny = shiny_on
        .then(|| surfaces.shiny(file_id, terrain, surface.shiny_plate()))
        .flatten()
        .inspect(|shiny| {
            report(&format_args!(
                "map {file_id}: terrain shiny: {} of {} chunks shine, {} cubes, bump plate {:?}, \
                 params {:?}",
                shiny.chunk_cube.iter().filter(|c| **c >= 0).count(),
                shiny.chunk_cube.len(),
                shiny.cubes.len(),
                surface.shiny_plate(),
                shiny.params,
            ));
        })
        .map(|shiny| eden_render::terrain::shiny::TerrainShinyDesc {
            params: shiny.params,
            bump: shiny.bump,
            cubes: shiny
                .cubes
                .into_iter()
                .map(|(side, _, faces)| (side, faces))
                .collect(),
            chunk_cube: shiny.chunk_cube,
        });
    // The baked plate (`EDEN_SHADOWS=baked`); the ground is only unrelieved
    // without it, so a failure reports and draws on.
    let plate = eden_mapdraw::map_frame::terrain_plate(
        terrain,
        eden_render::light::TerrainEnv::UNLIT,
    )
    .inspect_err(|error| {
        report(&format_args!(
            "map {file_id}: the terrain plate will not bake, BAKED draws unrelieved: {error}"
        ));
    })
    .ok()
    .map(|(plate, placed)| (Arc::new(plate), placed));
    Some(Ground {
        whole: surface.outcome().failed() == 0,
        mesh: Arc::new(mesh),
        tiles: Arc::new(tiles),
        shiny: shiny.map(Arc::new),
        plate,
    })
}

/// `content`'s environment decoded again, after a cinematic
/// `EnvFade` (`eden_client::map_content::sky::push_env_fade`): the sky, the terrain
/// light and fog, the map light, the post block, the water and the volumes'
/// light. The baked terrain plate and the cloud sheet's terrain cut are the
/// load's (they read the terrain, not the environment). The caller uploads
/// the result again (`map_view::upload::upload_environment`).
pub fn refresh_environment(
    content: &mut MapContent,
    loader: &eden_client::map_content::geometry::MapLoader,
) {
    let file_id = content.file_id;
    let anchor = light_anchor(file_id, loader, content.spawn);
    let light = load_terrain_light(file_id, (loader, anchor));
    let mut sky = load_map_sky(file_id, loader);
    for sheet in sky.iter_mut().flat_map(|sky| sky.sheets.iter_mut()) {
        if let Some((_, old)) = content.sky.as_ref().and_then(|old| old.sheet(sheet.record)) {
            sheet.cut.clone_from(&old.cut);
            sheet.cut_rect = old.cut_rect;
        }
    }
    // The ground's own doubling, not the models'.
    let doubles_ground = content.env.sun_colour[3] > 1.5;
    let env = terrain_environment(file_id, light, sky.as_ref(), doubles_ground)
        .with_lightmap_of(&content.env);
    let doubles_models = content.lighting.mod2x;
    content.lighting = map_lighting(file_id, (&env, doubles_models), (loader, anchor));
    content.env = env;
    content.sky = sky;
    content.post = load_map_post(file_id, loader);
    content.water = load_map_water(file_id, loader);
    content.sun_intensity = loader
        .terrain_light_at(file_id, anchor)
        .map(|l| l.sun_intensity);
    content.terrain_light = loader.terrain_light_at(file_id, anchor);
    content.light_zones = loader
        .light_zones(file_id)
        .filter(eden_client::map_content::sky::LightZones::varies);
}

/// The replay's spawn `(x, y)` on `file_id`'s own heightfield, resolved
/// before anything is baked, so a spawn the map does not cover is reported as
/// such rather than silently becoming a framed view of the whole map.
fn spawn_ground(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    (x, y): (f32, f32),
) -> Option<[f32; 3]> {
    let ground = eden_base::ground::Ground::of(terrain).position((x, y));
    match ground {
        Some([_, _, z]) => report(&format_args!(
            "map {file_id}: the replay's spawn ({x}, {y}) stands at z={z} on this \
             map's own ground -- the camera opens there"
        )),
        None => report(&format_args!(
            "map {file_id}: the replay's spawn ({x}, {y}) is OUTSIDE this map's \
             heightfield, so the camera opens framed on the map instead and NOTHING \
             on screen is placed by the replay"
        )),
    }
    ground
}

/// The map's post block, saying what it is: the bloom, and the grey the
/// client's full-frame quad draws with (`eden_render::post`).
fn load_map_post(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
) -> Option<eden_client::map_content::sky::MapPost> {
    let post = loader.post(file_id);
    report(&format_args!(
        "map {file_id}: post {}",
        post.map_or_else(
            || "none: the environment would not decode".to_owned(),
            |post| format!("bloom {:.4}, grey {:?}", post.bloom, post.grey)
        )
    ));
    post
}

/// Where the load blends the map light (`eden_client::map_content::sky::zone_light_at`):
/// the load's spawn, else the map's start point (`map_load::spawn::explorer_spawn`).
/// The frame loop re-blends it at the look-at point from the first frame
/// (`MapContent::light_zones`).
fn light_anchor(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
    spawn: Option<[f32; 3]>,
) -> Option<[f32; 2]> {
    let anchor = spawn
        .map(|[x, y, _]| [x, y])
        .or_else(|| super::spawn::explorer_spawn(file_id, loader).map(|(x, y)| [x, y]));
    report(&format_args!(
        "map {file_id}: map light blended at {anchor:?}"
    ));
    anchor
}

/// The map's terrain light, or `UNLIT` when its environment will not decode,
/// saying which.
fn load_terrain_light(
    file_id: u32,
    (loader, anchor): (
        &eden_client::map_content::geometry::MapLoader,
        Option<[f32; 2]>,
    ),
) -> eden_render::light::TerrainLight {
    loader.terrain_light_at(file_id, anchor).map_or_else(
        || {
            report(&format_args!(
                "map {file_id}: no terrain light -- its environment would not \
                 decode. The ground draws at flat tile colour"
            ));
            eden_render::light::TerrainLight::UNLIT
        },
        |map_light| {
            let light = eden_render::light::terrain_light(
                map_light.sun_bgr,
                map_light.sun_intensity,
                map_light.ambient_bgr,
                map_light.ambient_intensity,
                map_light.sun_direction,
            );
            report(&format_args!(
                "map {file_id}: sun elevation {:.3}, lit colour {:?}, ambient {:?}",
                map_light.sun_direction[2], light.diffuse_plus_ambient, light.ambient,
            ));
            light
        },
    )
}

/// The map's textured terrain mesh.
///
/// The join the composition root exists to perform: `eden-client`'s plain
/// per-cell data on one side, `eden-render`'s layout and surface types on the
/// other, and neither crate naming the other's.
fn bake_terrain(
    file_id: u32,
    terrain: &eden_client::map_content::geometry::MapTerrain,
    surface: &eden_client::map_content::textures::MapSurface,
) -> Option<eden_render::terrain::TerrainMesh> {
    if surface.outcome().skipped.is_some() || surface.texture_ids().is_empty() {
        report(&format_args!(
            "map {file_id}: no terrain texture table ({:?}), so there is nothing to \
             draw the ground with",
            surface.outcome().skipped
        ));
        return None;
    }
    let layout = eden_render::terrain::texture::TerrainTextureLayout::new(
        surface.texture_ids(),
        surface.priorities(),
    )
    .map_err(|error| {
        report(&format_args!(
            "map {file_id}: terrain palette refused: {error}"
        ));
    })
    .ok()?;
    if !layout.priorities_are_non_decreasing() {
        // Reported and drawn anyway: the layer order is then not the usual one,
        // which is a fact about the map rather than a reason to refuse it.
        report(&format_args!(
            "map {file_id}: tag 4 blend priorities decrease -- layer order is not \
             the usual one"
        ));
    }
    // The RAW variation codes. `TerrainSurface::new` applies the "0 means
    // randomise" rule; resolving them on the client side as well would resolve
    // twice, and reading them as quadrant indices would freeze almost every
    // cell onto quadrant 0.
    let render_surface = eden_render::terrain::texture::TerrainSurface::new(
        layout,
        surface.tiles(),
        surface.variations(),
        surface.cells_x(),
        surface.cells_y(),
    )
    .map_err(|error| {
        report(&format_args!(
            "map {file_id}: terrain surface refused: {error}"
        ));
    })
    .ok()?;

    let grid =
        eden_render::terrain::HeightGrid::new(terrain.heights(), terrain.columns(), terrain.rows())
            .ok()?;
    let placement = eden_render::terrain::GridPlacement::new(
        terrain.origin(),
        terrain.column_step(),
        terrain.row_step(),
        terrain.height_step(),
    )
    .ok()?;
    eden_render::terrain::build_textured(&grid, &placement, &render_surface, MAP_PATCH_CELLS)
        .map_err(|error| {
            report(&format_args!(
                "map {file_id}: textured mesh refused: {error}"
            ));
        })
        .ok()
}

/// One [`TileLevels`](eden_render::terrain::pass::TileLevels) per array slice.
///
/// The palette's slices are the **distinct** texture ids, so several tile types
/// can share one slice; the array takes one entry per distinct id in the
/// palette's order ([`tile_slices`]). A tile that failed to decode keeps its
/// slice as [`missing_tile`], so the tiles after it do not shift; the caller
/// reports how many did.
pub fn bake_tiles(
    file_id: u32,
    surface: &eden_client::map_content::textures::MapSurface,
) -> Option<Vec<eden_render::terrain::pass::TileLevels>> {
    let placeholder = missing_tile(surface);
    let levels = surface
        .textures()
        .iter()
        .map(|texture| {
            let texture = texture.as_ref()?;
            // A `DXT3` tile keeps its blocks; the array uploads them as `BC2`.
            texture
                .dxt3_levels()
                .map_or_else(
                    || eden_render::terrain::pass::TileLevels::new(texture.levels().to_vec()),
                    |blocks| eden_render::terrain::pass::TileLevels::dxt3(blocks.to_vec()),
                )
                .inspect_err(|error| {
                    report(&format_args!(
                        "map {file_id}: a decoded tile is the wrong size: {error}"
                    ));
                })
                .ok()
        })
        .collect();
    let (out, refused) = tile_slices(surface.texture_ids(), levels, placeholder.as_ref());
    if refused > 0 {
        report(&format_args!(
            "map {file_id}: {refused} tile textures did not resolve; the ground draws \
             with {} slices",
            out.len()
        ));
    }
    if out.is_empty() {
        report(&format_args!(
            "map {file_id}: no tile texture resolved, so the ground has nothing to \
             sample"
        ));
        return None;
    }
    Some(out)
}

/// The tile array's entries from each tile type's file id and levels (`None`:
/// it did not resolve), and how many did not resolve: one entry per
/// **distinct** id in first-seen order, the slices
/// `TerrainTextureLayout::new` gives the mesh, each from the first tile type
/// naming it; one that did not resolve keeps its slice as `placeholder`.
fn tile_slices<T: Clone>(
    ids: &[u32],
    levels: Vec<Option<T>>,
    placeholder: Option<&T>,
) -> (Vec<T>, usize) {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut refused = 0_usize;
    for (id, entry) in ids.iter().zip(levels) {
        if !seen.insert(*id) {
            continue;
        }
        if let Some(levels) = entry {
            out.push(levels);
        } else {
            refused = refused.saturating_add(1);
            out.extend(placeholder.cloned());
        }
    }
    (out, refused)
}

/// An opaque grey tile in the first decoded tile's form and mip count (one
/// array has one format and one level count); `None` with no decoded tile.
fn missing_tile(
    surface: &eden_client::map_content::textures::MapSurface,
) -> Option<eden_render::terrain::pass::TileLevels> {
    /// One `DXT3` block: alpha all opaque, both colours RGB565 grey, index 0.
    const GREY_BLOCK: [u8; 16] = [
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x10, 0x84, 0x10, 0x84, 0, 0, 0, 0,
    ];
    const GREY_TEXEL: [u8; 4] = [128, 128, 128, 255];
    let first = surface.textures().iter().flatten().next()?;
    let grey = |levels: &[Vec<u8>], unit: &[u8]| -> Vec<Vec<u8>> {
        levels
            .iter()
            .map(|level| {
                level
                    .chunks_exact(unit.len())
                    .flat_map(|_| unit.iter().copied())
                    .collect()
            })
            .collect()
    };
    match first.dxt3_levels() {
        Some(blocks) => {
            eden_render::terrain::pass::TileLevels::dxt3(grey(blocks, &GREY_BLOCK)).ok()
        }
        None => eden_render::terrain::pass::TileLevels::new(grey(first.levels(), &GREY_TEXEL)).ok(),
    }
}

#[cfg(test)]
mod tile_tests {
    use super::tile_slices;

    /// One array entry per distinct file id, in first-seen order (the
    /// slices the mesh indexes), and a tile that did not resolve keeps its
    /// slice as the stand-in. **Fails if** the array is built per tile type
    /// again, or a failed tile is skipped.
    #[test]
    fn the_tile_array_has_one_entry_per_distinct_texture() {
        // Tile types 0..5 name files 10, 20, 10, 30, 40; file 20 failed.
        let ids = [10, 20, 10, 30, 40];
        let levels = vec![Some("a"), None, Some("a"), Some("c"), Some("d")];
        let (out, refused) = tile_slices(&ids, levels, Some(&"grey"));
        assert_eq!(out, ["a", "grey", "c", "d"]);
        assert_eq!(refused, 1);
    }
}
