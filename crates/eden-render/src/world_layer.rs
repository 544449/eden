//! The map layer `WindowUi` and `OffscreenMap` both own: the terrain, sky,
//! cloud sheet and water scenes, their per-frame views, the water
//! reflection's target and views, the env probe and the post grey — and the setters whose bodies were
//! the same text on both types. The loaders stay on the two types:
//! they build passes against each one's own subpass, shadow map and OIT pair.

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    render_pass::Subpass,
};

use crate::{
    compose::{FootprintScene, RingScene, SkyScene, SunScene, TerrainView, WaterScene},
    day_sky::SkyCamera,
    device::RenderDevice,
    error::RenderError,
    sky::{SkyFrame, SkyPass, SunPass},
    terrain::pass::{Sea, TerrainScene},
    water::WaterFrame,
};

/// Day and Night's glow while its row is on, or that of the light it gives.
#[derive(Debug, Default)]
pub(crate) struct WorldGlow {
    /// The two rows' strengths, one of them over 0.
    strengths: [f32; 2],
    /// The light has begun ([`crate::Scene::glow_can_light`]).
    lights: bool,
    /// The light's pass, while its row is on and something glowed.
    light_pass: Option<crate::glow::light::ScreenLightPass>,
    /// This frame's light, `None` when nothing glows.
    pub(crate) light: Option<std::sync::Arc<vulkano::image::view::ImageView>>,
    /// Made by the first frame in which something glows.
    pass: Option<crate::glow::GlowPass>,
    /// This frame's, `None` when nothing glows.
    pub(crate) frame: Option<crate::glow::Glow>,
}

#[cfg(test)]
impl WorldGlow {
    /// Whether anything is held for the light.
    pub(crate) fn holds_light(&self) -> bool {
        self.light_pass.is_some() || self.light.is_some()
    }

    /// What gives the light (`screen_light_from.frag`).
    pub(crate) fn lights_from(&self) -> Option<&std::sync::Arc<vulkano::image::Image>> {
        self.light_pass.as_ref()?.from()
    }
}

/// See the module docs.
#[derive(Debug, Default)]
pub struct WorldLayer {
    /// The map's terrain, uploaded once and redrawn every frame, plus the
    /// camera and control word the next frame draws it with.
    ///
    /// **Owned by the frame for the same reason its `scene` is.** A
    /// `TerrainScene` is built against the frame's subpass and its pipeline depth-tests, so it is
    /// only valid while `render_pass` declares a depth attachment -- the same
    /// coupling `WindowUi`'s `scene` field docs describe, and the reason
    /// [`crate::WindowUi::load_terrain`] refuses on the colour-only path.
    ///
    /// It also keeps `vulkano` out of the caller: `eden-cli` may not name
    /// `Subpass` or `Subbuffer`, so it hands over plain data and this type does
    /// the rest.
    pub(crate) terrain: Option<TerrainScene>,
    /// The camera, control word and map environment the next terrain draw
    /// takes.
    pub(crate) terrain_view: TerrainView,
    /// The map's sky shell and the pipeline that draws it, or `None`.
    ///
    /// **`None` is ordinary, not a failure.** An interior map has a ground and
    /// no sky, and `eden_client::map_content::sky::load_map_sky` says so with an
    /// `Option`; the frame simply leaves the clear colour where the shell
    /// would be, which is what the client does on an interior.
    ///
    /// Owned for `terrain`'s reasons: the pipeline is built
    /// against this window's subpass and depth-tests, and the caller may name
    /// neither `Subpass` nor `Subbuffer`.
    pub(crate) sky: Option<SkyScene>,
    /// What the **next** frame draws the sky with, or `None` before the
    /// composition root has aimed once. Nothing is drawn without it: a shell
    /// rendered through a stale or invented matrix is a picture that disagrees
    /// with the ground under it.
    pub(crate) sky_view: Option<SkyFrame>,
    /// What Day and Night draws on `sky`, which is tinted while it is set
    /// ([`crate::WorldFrame::set_day_sky`]).
    pub(crate) day_sky: Option<crate::day_sky::DaySkyPass>,
    /// What it is drawn from ([`crate::WorldFrame::set_day_image`]).
    pub(crate) day_images: crate::day_sky::DayImages,
    /// The overhead cloud sheet (the client's cloud) and its mesh; dropped with the sky.
    pub(crate) cloud_sheet: Option<(crate::sky::CloudSheetPass, crate::sky::SkyMesh)>,
    /// What the next frame draws the sheet with.
    pub(crate) sheet_view: Option<crate::sky::SheetFrames>,
    /// The map's water disc and the pipeline that draws it, or `None`.
    ///
    /// `None` on every map that authors no water, and on the ones whose record
    /// draws nothing — `eden_client::map_content::water::is_drawn`. Owned for `sky`'s
    /// reasons.
    pub(crate) water: Option<WaterScene>,
    /// What the **next** frame draws the water with, or `None` before the
    /// composition root has aimed once. Unlike the sky's, this one moves every
    /// frame: it carries the bobbing plane height and the scroll clock.
    pub(crate) water_view: Option<WaterFrame>,
    /// The mirrored camera's sky frame; `None` draws no reflection.
    pub(crate) water_reflection_view: Option<SkyFrame>,
    /// The mirrored eye the reflection draws the terrain from; `None` draws
    /// the sky only.
    pub(crate) water_reflection_eye: Option<[f32; 3]>,
    /// The mirrored eye and target, and the sea's z, the reflection draws the
    /// props from; `None` draws none.
    pub(crate) water_reflection_props: Option<(crate::ScenePose, f32)>,
    /// The water's planar reflection target: `Some` with a
    /// scene on a `WindowUi`, with a depth target on an `OffscreenMap`.
    pub(crate) water_reflect: Option<crate::water::reflect::WaterReflect>,
    /// The env probe's cube while `EDEN_PROBE=1`
    /// (`crate::probe_target`); `None` while off.
    pub(crate) env_probe: Option<crate::probe_target::EnvProbe>,
    /// Its grey for the loaded map, [`crate::WindowUi::set_post_grey`].
    pub(crate) post_grey: Option<u8>,
    /// The selection rings ([`crate::select_ring`]) on the loaded terrain's
    /// ground, the rings the next frame draws and their clock. `Some` from
    /// construction on an `OffscreenMap`, with the scene on a `WindowUi`
    /// (`None` on its colour-only path).
    pub(crate) ring: Option<RingScene>,
    /// The ground footprints ([`crate::footprints`]); `Some` as `ring`.
    pub(crate) footprints: Option<FootprintScene>,
    /// The agents' health bars and arrows ([`crate::agent_markers`]), drawn
    /// after the world; `Some` as `ring`.
    pub(crate) markers: Option<crate::agent_markers::AgentMarkerPass>,
    /// Their own picture while Day and Night finishes the frame
    /// ([`WorldLayer::record_markers_apart`]).
    pub(crate) marker_layer: Option<crate::marker_layer::MarkerLayer>,
    /// The picture of what keeps its colour then: the rings, and the scene's
    /// ([`crate::Scene::set_keeps_colour`]).
    pub(crate) kept_layer: Option<crate::marker_layer::MarkerLayer>,
    /// The sun shadow map. `WindowUi` builds it with the first
    /// map's terrain (`EDEN_SHADOWS`' mode: a pregame window never pays its
    /// 64 MB); `OffscreenMap` at construction, always `Some`.
    pub(crate) shadow: Option<crate::shadow::ShadowMap>,
    /// The air's fog pass while the weather has fog; `None`
    /// costs nothing.
    pub(crate) fog: Option<crate::fog::FogPass>,
    /// The glow of flames ([`crate::WorldFrame::set_day_finish`]); `None` costs
    /// nothing.
    pub(crate) glow: Option<WorldGlow>,
    /// The client's full-frame post quad ([`crate::post`]), drawn over the
    /// world when `post_grey` is set; `Some` as `ring`.
    pub(crate) post: Option<crate::post::PostPass>,
    /// The OIT pair (`crate::oit`), used while `EDEN_OIT=1`; `None`
    /// on a device without `independentBlend` or on an MSAA world.
    pub(crate) oit: Option<crate::oit::Oit>,
    /// The next map's ground and water pipelines, being built
    /// ([`crate::WindowUi::warm_ground`]).
    pub(crate) ground_warm: crate::ground_warm::GroundWarm,
}

impl WorldLayer {
    /// As `WindowUi::set_post_grey` and `OffscreenMap::set_post_grey`.
    pub(crate) fn set_post_grey(&mut self, grey: Option<u8>) {
        self.post_grey = grey;
    }

    /// As `WindowUi::set_terrain_tiles` and `OffscreenMap::set_terrain_tiles`.
    pub(crate) fn set_terrain_tiles(
        &mut self,
        tiles: &[crate::terrain::pass::TileLevels],
    ) -> Result<(), RenderError> {
        match self.terrain.as_mut() {
            Some(terrain) => terrain.set_tiles(tiles),
            None => Ok(()),
        }
    }

    /// As [`crate::WorldFrame::set_terrain_map_lights`].
    pub(crate) fn set_terrain_map_lights(
        &mut self,
        lights: &[crate::light::OmniLight],
    ) -> Result<(), RenderError> {
        match self.terrain.as_mut() {
            Some(terrain) => terrain.set_map_lights(lights),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_terrain_shiny` and `OffscreenMap::set_terrain_shiny`.
    pub(crate) fn set_terrain_shiny(
        &mut self,
        desc: &crate::terrain::shiny::TerrainShinyDesc,
    ) -> Result<(), RenderError> {
        match self.terrain.as_mut() {
            Some(terrain) => terrain.set_shiny(desc),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_cloud_sheet_view` and `OffscreenMap::set_cloud_sheet_view`.
    pub(crate) fn set_cloud_sheet_view(&mut self, frames: crate::sky::SheetFrames) {
        self.sheet_view = Some(frames);
    }

    /// As `WindowUi::set_sky_ramp` and `OffscreenMap::set_sky_ramp`.
    pub(crate) fn set_sky_ramp(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut() {
            Some(sky) => sky.pass.set_ramp(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_sky_cloud` and `OffscreenMap::set_sky_cloud`.
    pub(crate) fn set_sky_cloud(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut() {
            Some(sky) => sky.pass.set_cloud(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_sky_cloud_shell` and `OffscreenMap::set_sky_cloud_shell`.
    pub(crate) fn set_sky_cloud_shell(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut() {
            Some(sky) => sky.pass.set_cloud_shell(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::add_sky_texture` and `OffscreenMap::add_sky_texture`.
    pub(crate) fn add_sky_texture(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut() {
            Some(sky) => sky.pass.add_texture(key, width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::select_skies` and `OffscreenMap::select_skies`.
    pub(crate) fn select_skies(
        &mut self,
        skies: [Option<crate::sky::SkySelect>; 2],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut() {
            Some(sky) => sky.pass.select(skies),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_sun_texture` and `OffscreenMap::set_sun_texture`.
    pub(crate) fn set_sun_texture(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.sky.as_mut().and_then(|sky| sky.sun.as_mut()) {
            Some(sun) => sun.pass.set_texture(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::clear_sun` and `OffscreenMap::clear_sun`.
    pub(crate) fn clear_sun(&mut self) {
        if let Some(sky) = self.sky.as_mut() {
            sky.sun = None;
        }
    }

    /// As `WindowUi::clear_sky` and `OffscreenMap::clear_sky`.
    pub(crate) fn clear_sky(&mut self) {
        self.sky = None;
        self.sky_view = None;
        self.drop_day_sky();
        self.cloud_sheet = None;
        self.sheet_view = None;
    }

    /// As `WindowUi::set_sky_view` and `OffscreenMap::set_sky_view`.
    pub(crate) fn set_sky_view(&mut self, frame: SkyFrame) {
        self.sky_view = Some(frame);
    }

    /// As `WindowUi::set_water_pattern` and `OffscreenMap::set_water_pattern`.
    pub(crate) fn set_water_pattern(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_pattern(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_water_shore` and `OffscreenMap::set_water_shore`.
    pub(crate) fn set_water_shore(
        &mut self,
        shore: Option<&crate::water::shore::ShoreUpload<'_>>,
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_shore(shore),
            None => Ok(()),
        }
    }

    /// As `WindowUi::clear_water` and `OffscreenMap::clear_water`.
    pub(crate) fn clear_water(&mut self) {
        self.water = None;
        self.water_view = None;
        self.water_reflection_view = None;
        self.water_reflection_eye = None;
        self.water_reflection_props = None;
    }

    /// As `WindowUi::set_water_reflection_eye` and `OffscreenMap::set_water_reflection_eye`.
    pub(crate) fn set_water_reflection_eye(&mut self, eye: Option<[f32; 3]>) {
        self.water_reflection_eye = eye;
    }

    /// As `WindowUi::set_water_reflection_props` and `OffscreenMap::set_water_reflection_props`.
    pub(crate) fn set_water_reflection_props(&mut self, props: Option<(crate::ScenePose, f32)>) {
        self.water_reflection_props = props;
    }

    /// As `WindowUi::set_water_view` and `OffscreenMap::set_water_view`.
    pub(crate) fn set_water_view(&mut self, frame: WaterFrame) {
        self.water_view = Some(frame);
    }

    /// As `WindowUi::hide_water` and `OffscreenMap::hide_water`.
    pub(crate) fn hide_water(&mut self) {
        self.water_view = None;
        self.water_reflection_view = None;
        self.water_reflection_eye = None;
        self.water_reflection_props = None;
    }

    /// As `WindowUi::set_water_reflection_view` and `OffscreenMap::set_water_reflection_view`.
    pub(crate) fn set_water_reflection_view(&mut self, frame: Option<SkyFrame>) {
        self.water_reflection_view = frame;
    }

    /// As `WindowUi::set_water_colours` and `OffscreenMap::set_water_colours`.
    pub(crate) fn set_water_colours(
        &mut self,
        pattern: [f32; 4],
        absorption: [f32; 4],
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_colours(pattern, absorption),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_water_fog` and `OffscreenMap::set_water_fog`.
    pub(crate) fn set_water_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_fog(fog_params, fog_colour),
            None => Ok(()),
        }
    }

    /// As `WorldFrame::set_shore_light`.
    pub(crate) fn set_shore_light(
        &mut self,
        tint: [f32; 3],
        ambient: [f32; 3],
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_shore_light(tint, ambient),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_water_rain` and `OffscreenMap::set_water_rain`.
    pub(crate) fn set_water_rain(&mut self, rain: f32) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_rain(rain),
            None => Ok(()),
        }
    }

    /// The next frame's water knows its depth, and lights the ground under it,
    /// while the option has it so (`crate::water::depth`); the weather's snow
    /// glints while its own has it so.
    fn set_ground_extras(&mut self, device: &RenderDevice) -> Result<(), RenderError> {
        use crate::water::depth;

        let ground = self
            .terrain
            .as_ref()
            .filter(|_| self.water.is_some() && depth::wanted(device))
            .and_then(TerrainScene::heights)
            .cloned();
        if let Some(water) = self.water.as_mut() {
            water.pass.set_depth(ground.as_ref())?;
        }
        if let Some(terrain) = self.terrain.as_mut() {
            let sea = self.water_view.as_ref().filter(|_| ground.is_some());
            let sea = sea.map(|sea| Sea {
                plane_z: sea.plane_z,
                time: sea.time,
            });
            let shadow = self.shadow.as_ref();
            let glint = shadow.is_some_and(crate::shadow::ShadowMap::snow_glints);
            terrain.set_extra(sea.as_ref(), glint)?;
        }
        Ok(())
    }

    /// As [`crate::WorldFrame::set_day_water`].
    pub(crate) fn set_day_water(
        &mut self,
        terms: Option<crate::day_water::DayWater>,
    ) -> Result<(), RenderError> {
        let sheet = self.day_images.sheet();
        match self.water.as_mut() {
            Some(water) => water.pass.set_day(terms, sheet),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_water_perturb` and `OffscreenMap::set_water_perturb`.
    pub(crate) fn set_water_perturb(
        &mut self,
        texture: Option<(u32, u32, &[u8])>,
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_perturb(texture),
            None => Ok(()),
        }
    }

    /// As `WorldFrame::set_water_noise`.
    pub(crate) fn set_water_noise(
        &mut self,
        frames: &[(u32, u32, &[u8])],
    ) -> Result<(), RenderError> {
        match self.water.as_mut() {
            Some(water) => water.pass.set_noise(frames),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_ring_image` and `OffscreenMap::set_ring_image`.
    pub(crate) fn set_ring_image(
        &mut self,
        image: crate::select_ring::RingImage,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.ring.as_mut() {
            Some(ring) => ring.pass.set_image(image, width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_footprints` and `OffscreenMap::set_footprints`.
    pub(crate) fn set_footprints(&mut self, vertices: &[u8], indices: &[u32]) {
        if let Some(prints) = self.footprints.as_mut() {
            prints.vertices.clear();
            prints.vertices.extend_from_slice(vertices);
            prints.indices.clear();
            prints.indices.extend_from_slice(indices);
        }
    }

    /// As `WindowUi::set_footprint_normal_maps` and `OffscreenMap::set_footprint_normal_maps`.
    pub(crate) fn set_footprint_normal_maps(
        &mut self,
        width: u32,
        height: u32,
        layers: &[&[u8]],
    ) -> Result<(), crate::RenderError> {
        match self.footprints.as_mut() {
            Some(prints) => prints.pass.set_normal_maps(width, height, layers),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_ring_planes` and `OffscreenMap::set_ring_planes`.
    pub(crate) fn set_ring_planes(&mut self, planes: Vec<(u32, Vec<[f32; 3]>)>) -> usize {
        self.ring
            .as_mut()
            .map_or(0, |ring| ring.pass.set_planes(planes))
    }

    /// As `WindowUi::set_agent_shadow_image` and `OffscreenMap::set_agent_shadow_image`.
    pub(crate) fn set_agent_shadow_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.ring.as_mut() {
            Some(ring) => ring
                .pass
                .agent_shadows()
                .set_blob_image(width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_agent_shadows` and `OffscreenMap::set_agent_shadows`.
    pub(crate) fn set_agent_shadows(
        &mut self,
        shadows: &[crate::agent_shadow::AgentShadow],
        silhouettes: &[crate::agent_shadow::Silhouette],
        tile_side: u32,
    ) {
        if let Some(ring) = self.ring.as_mut() {
            ring.pass
                .agent_shadows()
                .set_shadows(shadows, silhouettes, tile_side);
        }
    }

    /// As `WindowUi::set_selection_rings` and `OffscreenMap::set_selection_rings`.
    pub(crate) fn set_selection_rings(
        &mut self,
        rings: &[crate::select_ring::SelectionRing],
        time: f32,
    ) {
        if let Some(ring) = self.ring.as_mut() {
            ring.rings.clear();
            ring.rings.extend_from_slice(rings);
            ring.time = time;
        }
    }

    /// As `WindowUi::set_marker_image` and `OffscreenMap::set_marker_image`.
    pub(crate) fn set_marker_image(
        &mut self,
        image: crate::agent_markers::MarkerTexture,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        match self.markers.as_mut() {
            Some(markers) => markers.set_image(image, width, height, rgba),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_agent_markers` and `OffscreenMap::set_agent_markers`.
    pub(crate) fn set_agent_markers(&mut self, draws: &[crate::agent_markers::MarkerDraw<'_>]) {
        if let Some(markers) = self.markers.as_mut() {
            markers.set_markers(draws);
        }
    }

    /// As `WindowUi::set_shadow_weather` and `OffscreenMap::set_shadow_weather`.
    pub(crate) fn set_shadow_weather(&mut self, weather: crate::shadow::ShadowWeather) {
        if let Some(shadow) = self.shadow.as_mut() {
            shadow.set_weather(weather);
        }
    }

    /// As `WindowUi::set_shadow_reach` and `OffscreenMap::set_shadow_reach`.
    pub(crate) fn set_shadow_reach(&mut self, reach: Option<crate::shadow::ShadowReach>) {
        if let Some(shadow) = self.shadow.as_mut() {
            shadow.set_reach(reach);
        }
    }

    /// As `WindowUi::set_surface_terms` and `OffscreenMap::set_surface_terms`.
    pub(crate) fn set_surface_terms(&mut self, terms: crate::shadow::surface::SurfaceTerms) {
        if let Some(shadow) = self.shadow.as_mut() {
            shadow.set_surface_terms(terms);
        }
    }

    /// As `WindowUi::occlusion_heights` and `OffscreenMap::occlusion_heights`.
    #[must_use]
    pub(crate) fn occlusion_heights(
        &self,
    ) -> Vec<std::sync::Arc<crate::shadow::occlusion::OcclusionHeights>> {
        self.shadow
            .as_ref()
            .map_or_else(Vec::new, crate::shadow::ShadowMap::occlusion_heights)
    }

    /// As `WindowUi::shadow_mode` and `OffscreenMap::shadow_mode`.
    #[must_use]
    pub(crate) fn shadow_mode(&self) -> crate::shadow::settings::ShadowMode {
        self.shadow.as_ref().map_or_else(
            crate::shadow::settings::ShadowMode::from_env,
            crate::shadow::ShadowMap::mode,
        )
    }

    /// As `WindowUi::agents_cast` and `OffscreenMap::agents_cast`.
    #[must_use]
    pub(crate) fn agents_cast(&self) -> bool {
        let reach = self
            .shadow
            .as_ref()
            .and_then(crate::shadow::ShadowMap::reach);
        self.shadow_mode() == crate::shadow::settings::ShadowMode::Dynamic
            && reach.is_none_or(|reach| reach.agents.is_some())
    }

    /// As `WindowUi::shadow_map` and `OffscreenMap::shadow_map`.
    #[must_use]
    pub(crate) fn shadow_map(&self) -> Option<(crate::shadow::settings::ShadowMode, u32)> {
        let shadow = self.shadow.as_ref()?;
        Some((shadow.mode(), shadow.settings().size))
    }

    /// The sky loader both frames share: a new pass against `subpass`,
    /// which drops any sun and cloud sheet (`WindowUi::load_sky`).
    pub(crate) fn load_sky(
        &mut self,
        device: &RenderDevice,
        subpass: &Subpass,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        // Its sets' pools go with it, as the terrain's.
        let device = &device.with_own_descriptor_sets();
        let pass = SkyPass::new(device, subpass, desc, crate::sky::SHELL_DIFFUSE_OFFSET)?;
        let mesh = pass.upload(vertices, indices)?;
        self.sky = Some(SkyScene {
            pass,
            mesh,
            // A new sky has no sun until one is loaded. Dropping it here is
            // the whole reason the field lives in this struct — see `SkyScene`.
            sun: None,
        });
        self.cloud_sheet = None;
        self.sheet_view = None;
        Ok(())
    }

    /// As `WindowUi::load_cloud_sheet`, against `subpass`.
    pub(crate) fn load_cloud_sheet(
        &mut self,
        device: &RenderDevice,
        subpass: &Subpass,
        desc: eden_assets::model::MeshDesc,
        (vertices, indices): (&[u8], &[u8]),
        sheets: &[crate::sky::SheetImages<'_>],
    ) -> Result<(), RenderError> {
        // Its sets' pools go with it, as the terrain's.
        let device = &device.with_own_descriptor_sets();
        let mut pass = crate::sky::CloudSheetPass::new(
            device,
            subpass,
            desc,
            crate::sky::SHELL_DIFFUSE_OFFSET,
        )?;
        let mesh = pass.upload(vertices, indices)?;
        for images in sheets {
            pass.add_sheet(*images)?;
        }
        self.cloud_sheet = Some((pass, mesh));
        Ok(())
    }

    /// As `WindowUi::load_sun`, against `subpass`: no sky, nothing.
    pub(crate) fn load_sun(
        &mut self,
        device: &RenderDevice,
        subpass: &Subpass,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        let Some(sky) = self.sky.as_mut() else {
            return Ok(());
        };
        // Its sets' pools go with it, as the terrain's.
        let device = &device.with_own_descriptor_sets();
        let pass = SunPass::new(device, subpass, desc, crate::sky::SHELL_DIFFUSE_OFFSET)?;
        let mesh = pass.upload(vertices, indices)?;
        sky.sun = Some(SunScene { pass, mesh });
        Ok(())
    }

    /// As `WindowUi::load_water`, against `subpass`: the shadow and the OIT
    /// pair's depth pipeline when the layer holds them.
    pub(crate) fn load_water(
        &mut self,
        device: &RenderDevice,
        subpass: &Subpass,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
        shading: crate::water::WaterShading,
    ) -> Result<(), RenderError> {
        // Its sets' pools go with it, as the terrain's.
        let device = &device.with_own_descriptor_sets();
        self.ground_warm.wait_water();
        let mut pass = crate::water::WaterPass::new(device, subpass, desc)?;
        let mesh = pass.upload(vertices, indices)?;
        pass.set_shading(shading)?;
        if let Some(shadow) = self.shadow.as_ref() {
            pass.set_shadow(shadow.receiver())?;
        }
        self.water = Some(WaterScene { pass, mesh });
        Ok(())
    }

    /// `shadow` in the old map's place, keeping its weather and occlusion,
    /// bound to `scene` (the frame's, where it has one), the terrain and the
    /// water (`WindowUi::set_shadow_mode`).
    pub(crate) fn replace_shadow(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
        mut shadow: crate::shadow::ShadowMap,
    ) -> Result<(), RenderError> {
        // The overcast's softening outlives the rebuild.
        if let Some(old) = self.shadow.as_ref() {
            shadow.set_weather(old.weather());
            shadow.set_reach(old.reach());
            // And its occlusion map.
            shadow.set_occlusion(old.occlusion_on())?;
            // And the light of fires and the soft edges.
            shadow.set_point_lights(old.point_lights().cloned());
            shadow.set_soft(old.soft());
            // The next frame's finish is set already.
            shadow.finish_paints = old.finish_paints;
        }
        self.shadow = Some(shadow);
        self.rebind_shadow(scene)
    }

    /// Binds the shadow's receivers again: `scene` (where the frame has one),
    /// the terrain and the water.
    fn rebind_shadow(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
    ) -> Result<(), RenderError> {
        let Some(shadow) = self.shadow.as_ref() else {
            return Ok(());
        };
        if let Some(scene) = scene {
            scene.set_shadow(shadow)?;
        }
        if let Some(terrain) = self.terrain.as_mut() {
            terrain.set_shadow(shadow)?;
        }
        if let Some(water) = self.water.as_mut() {
            water.pass.set_shadow(shadow.receiver())?;
        }
        Ok(())
    }

    /// As `WindowUi::set_occlusion`, the receivers `scene` (where the frame
    /// has one), the terrain and the water.
    pub(crate) fn set_occlusion(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
        on: bool,
    ) -> Result<(), RenderError> {
        let Some(shadow) = self.shadow.as_mut() else {
            return Ok(());
        };
        if !shadow.set_occlusion(on)? {
            return Ok(());
        }
        // The receivers take the map (or the placeholder) and switch
        // their surface pipelines.
        self.rebind_shadow(scene)
    }

    /// As [`crate::WorldFrame::set_point_lights`].
    pub(crate) fn set_point_lights(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
        lights: Option<crate::point_lights::PointLights>,
    ) -> Result<(), RenderError> {
        if let Some(shadow) = self.shadow.as_mut()
            && shadow.set_point_lights(lights)
        {
            self.rebind_shadow(scene)?;
        }
        Ok(())
    }

    /// As [`crate::WorldFrame::set_soft_shadows`].
    pub(crate) fn set_soft_shadows(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
        soft: Option<[f32; 2]>,
    ) -> Result<(), RenderError> {
        if let Some(shadow) = self.shadow.as_mut()
            && shadow.set_soft(soft)
        {
            self.rebind_shadow(scene)?;
        }
        Ok(())
    }

    /// As `WindowUi::set_terrain_lightmap`; the grass in `scene` (where the
    /// frame has one) samples the same plate.
    pub(crate) fn set_terrain_lightmap(
        &mut self,
        scene: Option<&mut crate::scene::Scene>,
        array: &crate::terrain::lightmap::LightmapArray,
    ) -> Result<(), RenderError> {
        let Some(terrain) = self.terrain.as_mut() else {
            return Ok(());
        };
        terrain.set_lightmap(array)?;
        // The grass samples the same plate (the client's cluster light texture).
        let env = &self.terrain_view.env;
        match scene {
            Some(scene) => scene
                .set_cluster_light(terrain.plate(), (env.lightmap_placement, env.lightmap_grid)),
            None => Ok(()),
        }
    }

    /// As `WindowUi::set_air_fog`: `None` drops the pass; terms build it on
    /// first use with `build` (the frame's subpass, or its refusal).
    pub(crate) fn set_air_fog(
        &mut self,
        terms: Option<crate::fog::FogTerms>,
        build: impl FnOnce() -> Result<crate::fog::FogPass, RenderError>,
    ) -> Result<(), RenderError> {
        let Some(terms) = terms else {
            self.fog = None;
            return Ok(());
        };
        if self.fog.is_none() {
            self.fog = Some(build()?);
        }
        if let Some(fog) = self.fog.as_mut() {
            fog.set_terms(Some(terms));
        }
        Ok(())
    }

    /// How strongly flames glow, and light what stands around them
    /// ([`crate::day_finish::DayFinish::glows`]).
    pub(crate) fn set_glow(&mut self, strengths: [f32; 2]) {
        if strengths.iter().any(|&strength| strength > 0.0) {
            self.glow.get_or_insert_default().strengths = strengths;
        } else {
            self.glow = None;
        }
    }

    /// The glow of what gives off light in `scene`, behind this frame's
    /// camera prepass; nothing is recorded when nothing does.
    fn record_glow(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        scene: Option<&mut crate::Scene>,
        (world, device, subpass): (
            [u32; 2],
            &RenderDevice,
            &dyn Fn() -> Result<Subpass, RenderError>,
        ),
        gpu: Option<&crate::gpu_timing::GpuTimer>,
    ) -> Result<(), RenderError> {
        let Some(glow) = self.glow.as_mut() else {
            return Ok(());
        };
        glow.frame = None;
        glow.light = None;
        let [strength, mut light] = glow.strengths;
        if !crate::glow::light::supported(device) {
            light = 0.0;
        }
        if light <= 0.0 {
            glow.light_pass = None;
            glow.lights = false;
        }
        let shadow = self.shadow.as_ref();
        let depth = shadow.and_then(crate::shadow::ShadowMap::fog_depth);
        let cloth = shadow.and_then(crate::shadow::ShadowMap::cloth_depth);
        let (Some(scene), Some(depth)) = (scene, depth) else {
            return Ok(());
        };
        if light > 0.0 && !glow.lights {
            glow.lights = scene.glow_can_light()?;
            if !glow.lights {
                light = 0.0;
                if strength <= 0.0 {
                    return Ok(());
                }
            }
        }
        // A light shaft glows, but gives no light.
        let Some(glowing) = scene.prepare_glow(world, light > 0.0)? else {
            return Ok(());
        };
        glow.pass =
            crate::glow::GlowPass::of_world(glow.pass.take(), device, &subpass()?, light > 0.0)?;
        let Some(pass) = glow.pass.as_mut() else {
            return Ok(());
        };
        let prepass = (
            [&depth.view, cloth.as_ref().unwrap_or(&depth.view)],
            depth.size,
        );
        let lit = pass.lit().cloned();
        let drawn = pass.draw(builder, world, prepass, |builder, extent| {
            scene.record_glow(builder, extent, &glowing, lit.as_ref())
        })?;
        if let Some(deep) = drawn.deep() {
            crate::gpu_timing::stamp(gpu, builder, "glow's draws")?;
            let light_pass = match glow.light_pass.take() {
                Some(pass) => pass,
                None => crate::glow::light::ScreenLightPass::new(device)?,
            };
            let listed = shadow.and_then(crate::shadow::ShadowMap::point_lights);
            glow.light = Some(glow.light_pass.insert(light_pass).record(
                builder,
                ([drawn.alone(), deep], light),
                prepass,
                &self.terrain_view.camera,
                listed.map_or(&[], |lights| &lights.lights),
            )?);
            crate::gpu_timing::stamp(gpu, builder, "screen light")?;
        }
        if glowing.has_shafts() {
            pass.draw_more(builder, &drawn, |builder, extent| {
                scene.record_shafts(builder, extent, &glowing)
            })?;
        }
        glow.frame = Some(pass.blur(builder, drawn, strength)?);
        crate::gpu_timing::stamp(gpu, builder, "glow")
    }

    /// As [`crate::WorldFrame::set_day_sky`]: `None` drops the pass; terms
    /// build it on first use with `build`.
    pub(crate) fn set_day_sky(
        &mut self,
        terms: Option<&crate::day_sky::DaySkyTerms>,
        build: impl FnOnce(
            crate::day_sky::DaySkyTerms,
            &crate::day_sky::DayImages,
        ) -> Result<crate::day_sky::DaySkyPass, RenderError>,
    ) -> Result<(), RenderError> {
        // A painted sky leaves nothing of the map's to tint.
        let tint = (terms.filter(|terms| terms.painted.is_none())).map(|terms| &terms.tint);
        if let Some(sky) = self.sky.as_mut() {
            sky.pass.set_day(tint)?;
        }
        if let Some((sheet, _)) = self.cloud_sheet.as_mut() {
            sheet.set_day(tint)?;
        }
        match (terms, self.day_sky.as_mut()) {
            (None, _) => self.drop_day_sky(),
            (Some(terms), Some(sky)) if sky.is_for(terms) => sky.set_terms(terms),
            (Some(terms), _) => self.day_sky = Some(build(*terms, &self.day_images)?),
        }
        Ok(())
    }

    /// As [`crate::WorldFrame::set_day_image`].
    pub(crate) fn set_day_image(
        &mut self,
        device: &RenderDevice,
        image: crate::day_sky::DayImage,
        texels: ((u32, u32), &[u8]),
    ) -> Result<(), RenderError> {
        self.day_images.set(device, image, texels)?;
        match self.day_sky.as_mut() {
            Some(sky) => sky.set_images(&self.day_images),
            None => Ok(()),
        }
    }

    /// The day's sky, and a water that keeps its last reflection keeps none
    /// of it.
    fn drop_day_sky(&mut self) {
        if self.day_sky.take().is_some()
            && let Some(reflect) = self.water_reflect.as_mut()
        {
            reflect.forget();
        }
    }

    /// The world frame's work before its render pass begins, the same on
    /// `WindowUi::record_frame` and `OffscreenMap::render`:
    /// the sun shadow map, the air fog's
    /// prepass and terms, the agent silhouettes, the water reflection, the env
    /// probe's faces (`subpass`: the world's, asked only while the probe or the
    /// glow is on), the probe rebind and the glow. `[frame, world]` are the
    /// frame's and the world's extents. `marks` hears "shadow", "water reflection", "env probe" and "glow"
    /// (the window's CPU split). Returns the caster pass's stats and its CPU time.
    ///
    /// # Errors
    ///
    /// Whatever a pass's own record returns.
    #[allow(
        clippy::too_many_lines,
        reason = "the frame's pass order before its render pass, in one place"
    )]
    #[allow(
        clippy::type_complexity,
        reason = "the prepass's frame inputs, destructured in place"
    )]
    pub(crate) fn record_prepass(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        mut scene: Option<&mut crate::Scene>,
        ([frame, world], device, subpass): (
            [[u32; 2]; 2],
            &RenderDevice,
            &dyn Fn() -> Result<Subpass, RenderError>,
        ),
        gpu: Option<&crate::gpu_timing::GpuTimer>,
        marks: &mut dyn FnMut(&'static str),
    ) -> Result<(crate::shadow::caster::ShadowStats, std::time::Duration), RenderError> {
        // The sun shadow map, recorded before the main pass.
        let started = std::time::Instant::now();
        // The glow asks by its row, not by the frame: a prepass is dear to
        // make again each time a flame comes into view.
        let fog_wanted = self.glow.is_some()
            || self
                .fog
                .as_ref()
                .is_some_and(crate::fog::FogPass::wants_depth);
        // Only a mirror with the ground or models in it shows their light.
        let sea = (self.water_reflection_eye.is_some() || self.water_reflection_props.is_some())
            .then(|| self.water_view.as_ref().map(|water| water.plane_z))
            .flatten();
        let stats = match self.shadow.as_mut() {
            Some(shadow) => {
                shadow.set_render_scale(crate::render_scale::px_scale(frame, world));
                shadow.glows = self.glow.is_some();
                crate::shadow::frame::record_frame(
                    shadow,
                    builder,
                    (&self.terrain_view.camera, sea),
                    &self.terrain_view.env,
                    (self.terrain.as_ref(), scene.as_deref()),
                    (world, fog_wanted),
                    gpu,
                )?
            }
            None => crate::shadow::caster::ShadowStats::default(),
        };
        let shadow_cpu = started.elapsed();
        // The air's fog over this frame's camera prepass.
        if let Some(fog) = self.fog.as_mut() {
            fog.prepare(
                builder,
                self.shadow
                    .as_ref()
                    .and_then(crate::shadow::ShadowMap::fog_depth),
                world,
                &self.terrain_view.camera,
                &self.terrain_view.env,
            )?;
        }
        // The draws after the apply fog themselves.
        let air = self.fog.as_ref().and_then(crate::fog::FogPass::air_terms);
        let volume = self.fog.as_ref().and_then(|fog| fog.air_volume(world));
        if let Some(scene) = scene.as_deref_mut() {
            scene.set_air_fog(air, volume.clone())?;
        }
        if let Some(water) = self.water.as_mut() {
            water.pass.set_air_fog(air, volume)?;
        }
        self.set_ground_extras(device)?;
        // The accurate agent shadows' silhouettes.
        if let Some(ring) = self.ring.as_mut() {
            ring.pass
                .agent_shadows()
                .record_silhouettes(builder, scene.as_deref())?;
        }
        crate::gpu_timing::stamp(gpu, builder, "shadow agent silhouettes")?;
        marks("shadow");
        if let Some(sky) = self.day_sky.as_ref() {
            let [width, _] = world;
            // The size the reflection below is drawn at.
            let mirror = crate::water::reflect::client_size(world).map(|[width, _]| width);
            sky.prepare(
                self.sky_view.as_ref().map(|view| (view, width)),
                self.water_reflection_view.as_ref().zip(mirror),
            )?;
        }
        // The mirrored-camera target, before the main pass.
        // The day's sky changes with the hour, whatever else is reflected.
        let reflected =
            self.day_sky.is_some() || scene.as_deref().is_none_or(crate::Scene::any_reflected);
        crate::water::reflect::record_frame(
            builder,
            world,
            self.water_reflect.as_mut(),
            self.water.as_mut().map(|water| &mut water.pass),
            (
                crate::compose::sky_draw(
                    self.sky.as_ref(),
                    self.water_reflection_view.as_ref(),
                    None,
                    self.day_sky.as_ref().map(|sky| (sky, SkyCamera::Mirror)),
                ),
                self.terrain
                    .as_ref()
                    .zip(self.water_reflection_eye)
                    .map(|(terrain, eye)| crate::water::reflect::ReflectTerrain {
                        scene: terrain,
                        eye,
                        options: self.terrain_view.options,
                        env: self.terrain_view.env,
                        sea: self.water_view.as_ref().map(|w| w.plane_z),
                    }),
                scene.as_deref_mut().zip(self.water_reflection_props).map(
                    |(scene, (pose, sea))| crate::water::reflect::ReflectProps { scene, pose, sea },
                ),
            ),
            reflected,
        )?;
        crate::gpu_timing::stamp(gpu, builder, "water reflection")?;
        marks("water reflection");
        // The cube's faces, before the main pass (nothing,
        // and no subpass lookup, while off).
        if crate::probe_target::enabled() {
            let world_subpass = subpass()?;
            let pose = scene.as_deref().and_then(crate::Scene::pose);
            let mut faces = crate::probe_target::ProbeScene::new(
                self.terrain
                    .as_ref()
                    .map(|terrain| (terrain, self.terrain_view.options, self.terrain_view.env)),
                pose,
                scene.as_deref_mut(),
            );
            crate::probe_target::record_frame(
                builder,
                &mut self.env_probe,
                (device, &world_subpass),
                &mut faces,
                gpu,
            )?;
            marks("env probe");
        } else {
            self.env_probe = None;
            if let Some(scene) = scene.as_deref_mut() {
                scene.drop_probe_spares();
            }
        }
        // The wet surfaces sample the probe while it is
        // complete; a change rebinds the receivers (none while off), as
        // `WindowUi::set_occlusion` does.
        let view = self
            .env_probe
            .as_ref()
            .and_then(crate::probe_target::EnvProbe::view);
        if let Some(shadow) = self.shadow.as_mut()
            && shadow.set_probe(view)
        {
            self.rebind_shadow(scene.as_deref_mut())?;
        }
        // Last: the world's record takes the particles as they are left here.
        if self.glow.is_some() {
            self.record_glow(builder, scene, (world, device, subpass), gpu)?;
            marks("glow");
        } else if let Some(scene) = scene {
            scene.drop_glow_spare();
        }
        Ok((stats, shadow_cpu))
    }

    /// The world frame inside its render pass, after the caller began it and
    /// before it ends it, the same on both frames (`record_prepass`'s
    /// docs): the terrain, `world_order::record_world`'s bands with the sky,
    /// rings, footprints, water and OIT phases, then the agent markers and the
    /// post quad. `marks` hears "terrain", "world" and "markers, post".
    ///
    /// # Errors
    ///
    /// Whatever a pass's own record returns.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "WorldTargets is a bundle of borrows"
    )]
    pub(crate) fn record_pass(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        mut scene: Option<&mut crate::Scene>,
        targets: WorldTargets<'_>,
        gpu: Option<&crate::gpu_timing::GpuTimer>,
        marks: &mut dyn FnMut(&'static str),
    ) -> Result<(), RenderError> {
        let extent = targets.extent;
        // **The sky after the opaque bands, under every translucent one; the
        // water in band 5.** The client queues the sky atmosphere in band 3,
        // the sun in 4 and the water in 5 and draws bands 1 → 16.
        // The client shows a band-11 portal over the sky. Recorded after the
        // scene, the sky (z == w, LEQUAL, no write) painted over every no-write
        // translucent draw. One order for both surfaces:
        // `world_order::record_world`.
        let sheet = self
            .cloud_sheet
            .as_ref()
            .zip(self.sheet_view.as_ref())
            .map(|((pass, mesh), frames)| (pass, mesh, *frames));
        let sky = crate::compose::sky_draw(
            self.sky.as_ref(),
            self.sky_view.as_ref(),
            sheet,
            self.day_sky.as_ref().map(|sky| (sky, SkyCamera::Main)),
        );
        let water = crate::compose::water_draw(self.water.as_ref(), self.water_view.as_ref());
        let ring = crate::compose::ring_draw(self.ring.as_mut(), &self.terrain_view);
        let scene_copy = scene.as_deref().and_then(crate::Scene::scene_copy_view);
        // The soft weather batches' depth, for the main record only
        // (the reflection and probe records drew without it).
        if let Some(scene) = scene.as_deref_mut() {
            let oit = self.oit.as_mut().filter(|_| targets.oit.is_some());
            set_soft_depth(scene, (oit, self.shadow.as_ref()), extent)?;
        }
        let mut oit = match (self.oit.as_mut(), targets.oit) {
            (Some(oit), Some((colour, depth))) if crate::oit::enabled() => {
                // Under MSAA the pair's refraction copy is the twin's.
                let twin = (targets.twin)(scene_copy.clone());
                Some(oit.frame((colour, depth), extent, (scene_copy.clone(), twin), gpu)?)
            }
            _ => None,
        };
        // No pair (`EDEN_OIT=0`, no `independentBlend`): the untracked runs
        // take the twin (and its refraction passes the copy).
        let mut twin = if oit.is_none() {
            (targets.twin)(scene_copy)
        } else {
            None
        };
        let mut phases: Option<&mut dyn crate::oit::OitPhase> = match (oit.as_mut(), twin.as_mut())
        {
            (Some(frame), _) => Some(frame),
            (None, Some(twin)) => Some(twin),
            (None, None) => None,
        };
        // Terrain first of all: the ground everything else stands on, opaque
        // and depth-tested, so the depth buffer rejects what stands behind it.
        // (Nothing above records: the phases are built, not begun.) Its
        // patches after the first run untracked through the phase,
        // when its breaks are cheap (`OitPhase::cheap_breaks`).
        if let Some(terrain) = self.terrain.as_ref() {
            let view = &self.terrain_view;
            match phases.as_mut() {
                Some(phase) if phase.cheap_breaks() => terrain.record_untracked(
                    builder,
                    extent,
                    view.camera,
                    (view.options, view.env),
                    &mut **phase,
                )?,
                _ => terrain.record(builder, extent, view.camera, view.options, view.env)?,
            }
        }
        crate::gpu_timing::stamp(gpu, builder, "terrain")?;
        marks("terrain");
        // A terrain patch drew TRACKED (its head) over the
        // shadow receiver's images: later heads that read nothing else the
        // GPU wrote can go untracked, until this pass ends (the guard).
        let _receiver = self
            .terrain
            .as_ref()
            .filter(|terrain| terrain.last_drawn() > 0)
            .map(|terrain| ReceiverRead::on(terrain.device()));
        // The air fog's apply at the end of the opaque
        // group, over the prepass; every draw after it fogs itself.
        let apply = self.fog.as_ref().map(|fog| {
            crate::world_order::fog_splice(move |builder| fog.draw(builder, extent, gpu))
        });
        crate::world_order::record_world(
            builder,
            extent,
            scene.as_deref_mut(),
            (sky, apply),
            (
                ring,
                crate::compose::footprint_draw(
                    self.footprints.as_ref(),
                    self.terrain_view.camera,
                    &self.terrain_view.env,
                ),
            ),
            (water, phases),
            gpu,
        )?;
        crate::gpu_timing::stamp(gpu, builder, "world bands 5-16")?;
        if let Some(scene) = scene {
            scene.set_soft_depth(None)?;
        }
        // At the end of the opaque group (`apply` above).
        marks("world");
        // The agents' bars and arrows after the world, with the other
        // transparent overlays, on the terrain's camera and fog.
        if !targets.markers_apart {
            (self.marker_layer, self.kept_layer) = (None, None);
            self.draw_markers(builder, extent)?;
        }
        // The client's last full-frame draw, over everything the world drew.
        if let (Some(post), Some(grey)) = (self.post.as_ref(), self.post_grey) {
            post.record(builder, extent, grey)?;
        }
        crate::gpu_timing::stamp(gpu, builder, "markers, post")?;
        marks("markers, post");
        Ok(())
    }

    /// The agents' bars and arrows, inside a pass over the world's depth.
    ///
    /// # Errors
    ///
    /// As [`crate::agent_markers::AgentMarkerPass::draw`].
    fn draw_markers(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
    ) -> Result<(), RenderError> {
        let Some(markers) = self.markers.as_mut() else {
            return Ok(());
        };
        let view = &self.terrain_view;
        let frame = crate::agent_markers::MarkerFrame::new(view.camera, &view.env);
        markers.draw(builder, extent, &frame)
    }

    /// What the finish of a frame whose pass had
    /// [`WorldTargets::markers_apart`] takes from outside its picture, drawn
    /// after that pass against `world`'s colour and depth attachments.
    ///
    /// # Errors
    ///
    /// As [`crate::marker_layer::MarkerLayer`]'s,
    /// [`crate::agent_markers::AgentMarkerPass::draw`]'s,
    /// [`crate::select_ring::SelectRingPass::draw`]'s and
    /// [`crate::Scene::record`]'s.
    pub(crate) fn record_apart(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        scene: Option<&mut crate::Scene>,
        world: [&std::sync::Arc<vulkano::image::view::ImageView>; 2],
    ) -> Result<crate::marker_layer::Apart, RenderError> {
        Ok(crate::marker_layer::Apart {
            over: self.record_markers_apart(device, builder, world)?,
            kept: self.record_kept(device, builder, scene, world)?,
        })
    }

    /// Where the world's rings and what else keeps its colour are; `None` when
    /// none is on the frame.
    fn record_kept(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        scene: Option<&mut crate::Scene>,
        world: [&std::sync::Arc<vulkano::image::view::ImageView>; 2],
    ) -> Result<Option<crate::marker_layer::KeptColours>, RenderError> {
        use crate::marker_layer::{KeptColours, MarkerLayer, area_of};
        let [width, height, _] = world[1].image().extent();
        let extent = [width, height];
        let kept = scene.as_deref().map(|scene| scene.kept(extent));
        let kept = kept.transpose()?.flatten();
        let rings = self.ring.as_ref().map(|ring| &ring.pass);
        let areas = [
            rings.and_then(|rings| rings.area(extent)),
            kept.as_ref().and_then(|kept| {
                let boxes = kept.boxes.iter().map(|corners| corners.iter().copied());
                area_of(boxes, &self.terrain_view.camera, extent)
            }),
        ];
        let Some(area) = areas
            .into_iter()
            .flatten()
            .reduce(crate::marker_layer::both)
        else {
            return Ok(None);
        };
        let layer = match self.kept_layer.take() {
            Some(layer) if layer.fits(world) => layer,
            _ => MarkerLayer::new(device, world, self.marker_layer.as_ref())?,
        };
        let view = layer.record(builder, area, |builder| {
            if let Some(rings) = rings {
                rings.draw_again(builder, extent)?;
            }
            match scene.zip(kept.as_ref()) {
                Some((scene, kept)) => scene.record_kept(builder, extent, kept),
                None => Ok(()),
            }
        })?;
        self.kept_layer = Some(layer);
        Ok(Some(KeptColours::new(view, area)))
    }

    /// The bars and arrows that [`WorldTargets::markers_apart`] left out of the
    /// world's pass, in their own picture; `None` when none is on the frame.
    fn record_markers_apart(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        world: [&std::sync::Arc<vulkano::image::view::ImageView>; 2],
    ) -> Result<Option<crate::marker_layer::LaidMarkers>, RenderError> {
        let [width, height, _] = world[1].image().extent();
        let camera = &self.terrain_view.camera;
        let markers = self.markers.as_ref();
        let Some(area) = markers.and_then(|markers| markers.area(camera, [width, height])) else {
            return Ok(None);
        };
        let layer = match self.marker_layer.take() {
            Some(layer) if layer.fits(world) => layer,
            _ => crate::marker_layer::MarkerLayer::new(device, world, self.kept_layer.as_ref())?,
        };
        let view = layer.record(builder, area, |builder| {
            self.draw_markers(builder, [width, height])
        })?;
        self.marker_layer = Some(layer);
        // The post quad's `2 * grey / 255`, which the world has already.
        let grey = self.post_grey.filter(|_| self.post.is_some());
        let shade = grey.map_or(1.0, |grey| 2.0 * f32::from(grey) / 255.0);
        Ok(Some(crate::marker_layer::LaidMarkers { view, area, shade }))
    }
}

/// What [`WorldLayer::record_pass`] draws into, from the frame that began the
/// pass: the world's extent, the `[colour, depth]` the OIT pair composes over
/// (`None` without a depth attachment), and the twin phase's source (MSAA:
/// the untracked runs' framebuffer, given the scene copy).
pub(crate) struct WorldTargets<'a> {
    pub(crate) extent: [u32; 2],
    /// Leaves the agents' bars and arrows out: Day and Night finishes the
    /// frame, and they go over it ([`WorldLayer::record_apart`]).
    pub(crate) markers_apart: bool,
    pub(crate) oit: Option<(
        &'a std::sync::Arc<vulkano::image::view::ImageView>,
        &'a std::sync::Arc<vulkano::image::view::ImageView>,
    )>,
    pub(crate) twin: &'a dyn Fn(
        Option<std::sync::Arc<vulkano::image::view::ImageView>>,
    ) -> Option<crate::untracked::TwinPhase>,
}

/// `scene`'s soft weather depth for the main record: the shadow's
/// fog depth, with the OIT depth copy when `oit` is on (`None` when the frame
/// has no OIT targets).
fn set_soft_depth(
    scene: &mut crate::Scene,
    (oit, shadow): (
        Option<&mut crate::oit::Oit>,
        Option<&crate::shadow::ShadowMap>,
    ),
    extent: [u32; 2],
) -> Result<(), RenderError> {
    let soft = if scene.wants_soft_depth() {
        let copy = match oit {
            // An MSAA copy is not for a sampler.
            Some(oit) if crate::oit::enabled() && !oit.multisampled() => {
                Some(oit.depth_copy_at(extent)?)
            }
            _ => None,
        };
        crate::scene::particles::SoftDepth::of(
            shadow.and_then(crate::shadow::ShadowMap::fog_depth),
            [copy, shadow.and_then(crate::shadow::ShadowMap::cloth_depth)],
            extent,
        )
    } else {
        None
    };
    scene.set_soft_depth(soft.as_ref())
}

/// `RenderDevice::receiver_read` for the rest of the world
/// pass, cleared when it drops (every exit of `record_pass`; the water
/// reflection's pass holds one too).
pub(crate) struct ReceiverRead(crate::device::RenderDevice);

impl ReceiverRead {
    pub(crate) fn on(device: &crate::device::RenderDevice) -> Self {
        device.set_receiver_read(true);
        Self(device.clone())
    }
}

impl Drop for ReceiverRead {
    fn drop(&mut self) {
        self.0.set_receiver_read(false);
    }
}
