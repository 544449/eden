//! [`WorldFrame`]: the map-side calls of a frame that draws the world, once
//! for both such frames, [`crate::WindowUi`] and
//! [`crate::offscreen_map::OffscreenMap`].
//!
//! The setters are default methods over the frame's [`WorldLayer`]; only the
//! loaders, which build passes against each frame's own subpass, and the post
//! tint and blur, which each frame holds its own way, are per frame.
//! `eden-mapdraw`'s `MapSurface` adds the map loaders on top of this trait.

use crate::{
    agent_markers::{MarkerDraw, MarkerTexture},
    error::RenderError,
    point_lights::PointLights,
    scene::Scene,
    select_ring::{RingImage, SelectionRing},
    sky::SkyFrame,
    terrain::pass::{CameraRelative, TileLevels},
    water::{WaterFrame, WaterShading},
    world_layer::WorldLayer,
};

/// What of Day and Night a map that loads will be drawn with, as far as it is
/// known before its first frame ([`WorldFrame::expect_day`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComingDay {
    /// The light of fires ([`WorldFrame::set_point_lights`]).
    pub fires: bool,
    /// The sun's shadows have soft edges ([`WorldFrame::set_soft_shadows`]).
    pub soft: bool,
    /// The finish paints the light of the hour
    /// ([`crate::day_finish::DayFinish::paint`]).
    pub paints: bool,
}

/// A frame that draws the world: see the module docs.
pub trait WorldFrame {
    /// The frame's map layer and its prop scene (`None` on a window's
    /// colour-only path). Not for callers outside `eden-render`, which cannot
    /// name the layer.
    #[doc(hidden)]
    fn world_parts(&mut self) -> (&mut WorldLayer, Option<&mut Scene>);

    /// The frame's map layer, to read.
    #[doc(hidden)]
    fn world_layer(&self) -> &WorldLayer;

    /// Uploads a map's terrain, replacing whatever was loaded before.
    ///
    /// **The window seam, and it names no `vulkano` type.** `eden-cli` may not
    /// (only `eden-render` names vulkano, enforced by the crate-boundary check), so the
    /// caller hands over a mesh and decoded tiles — both `eden-render` types of
    /// plain data — and this method builds the pipeline, uploads the tile array
    /// and the vertex buffers, and holds them for as long as the map is shown.
    ///
    /// **This is the expensive call.** Measured on Riverside at 1280x720:
    /// ~427 ms here against ~1.7 ms to draw a frame. Call it once per map, on
    /// a load, never per frame.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] on a window built by
    /// [`crate::WindowUi::new`] rather than [`crate::WindowUi::with_scene`]:
    /// **the terrain pipeline depth-tests**, and a depth-testing pipeline
    /// cannot legally be built against a subpass whose render pass declares no
    /// depth attachment. Otherwise [`RenderError::Vulkan`] from the upload or
    /// pipeline creation.
    fn load_terrain(
        &mut self,
        mesh: &crate::terrain::TerrainMesh,
        tiles: &[TileLevels],
    ) -> Result<(), RenderError>;

    /// Uploads a map's sky shell, replacing whatever was loaded before.
    ///
    /// The caller hands over the shell's `MeshDesc` and its two byte blocks —
    /// exactly the three fields `eden_client::map_content::sky::MapSky` carries. The
    /// two texture slots start on the client's own `1x1` transparent black.
    /// Bind the map's own with [`WorldFrame::set_sky_ramp`] and
    /// [`WorldFrame::set_sky_cloud`] after this, and note the order: this call
    /// makes a **new** pass, so a ramp bound before it is discarded with the
    /// old one.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] as [`WorldFrame::load_terrain`].
    /// Otherwise as [`SkyPass::new`](crate::sky::SkyPass::new) and
    /// [`SkyPass::upload`](crate::sky::SkyPass::upload).
    fn load_sky(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError>;

    /// Uploads the map's overhead cloud sheet (the client's cloud) and binds its texture,
    /// replacing any sheet loaded before. The disc is
    /// `eden_client::map_content::sky::MapCloudSheet::geometry`'s.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] without a scene;
    /// [`crate::sky::CloudSheetPass::new`] / `upload` / `add_sheet`. Cloud `i`
    /// of `sheets` is [`crate::sky::SheetFrame::slot`] `i`.
    fn load_cloud_sheet(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        geometry: (&[u8], &[u8]),
        sheets: &[crate::sky::SheetImages<'_>],
    ) -> Result<(), RenderError>;

    /// Uploads the map's sun billboard, replacing whatever was loaded before.
    ///
    /// **Call it AFTER [`WorldFrame::load_sky`]**: `load_sky` builds a new
    /// pass and drops the sun with it. A no-op with no sky loaded, because the
    /// sprite is drawn inside the sky bracket. The texture slot starts on the
    /// client's `1x1` transparent black, which for the sprite is
    /// **invisible**; bind the map's own with [`WorldFrame::set_sun_texture`].
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] as [`WorldFrame::load_sky`].
    /// Otherwise as [`SunPass::new`](crate::sky::SunPass::new) and
    /// [`SunPass::upload`](crate::sky::SunPass::upload).
    fn load_sun(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError>;

    /// Uploads a map's water disc, replacing whatever was loaded before: the
    /// `MeshDesc` and the two byte blocks
    /// [`crate::water::disc::build_water_disc`] produced, plus the map's two
    /// authored colours (`shading` has no fallback worth drawing). Bind the
    /// pattern with [`WorldFrame::set_water_pattern`] after this; the call
    /// makes a **new** pass.
    ///
    /// # Errors
    ///
    /// [`RenderError::NoDepthAttachment`] as [`WorldFrame::load_sky`].
    /// Otherwise as [`WaterPass::new`](crate::water::WaterPass::new),
    /// [`WaterPass::upload`](crate::water::WaterPass::upload) and
    /// [`WaterPass::set_shading`](crate::water::WaterPass::set_shading).
    fn load_water(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
        shading: WaterShading,
    ) -> Result<(), RenderError>;

    /// The air's fog ([`crate::fog`]): `None` drops the pass
    /// (nothing recorded, nothing held); terms build it on first use.
    ///
    /// # Errors
    ///
    /// As [`crate::fog::FogPass::new`]; [`RenderError::NoDepthAttachment`]
    /// as [`WorldFrame::load_sky`].
    fn set_air_fog(&mut self, terms: Option<crate::fog::FogTerms>) -> Result<(), RenderError>;

    /// The map's sky tinted, and what Day and Night draws on it
    /// ([`crate::day_sky`]), or a painted sky in the place of all of it;
    /// `None`: the map's own (nothing recorded, nothing held). It draws only on a map with a sky ([`WorldFrame::load_sky`]),
    /// whose loading drops the tint: set it again for the next frame.
    ///
    /// # Errors
    ///
    /// As [`crate::day_sky::DaySkyPass::new`];
    /// [`RenderError::NoDepthAttachment`] as [`WorldFrame::load_sky`].
    fn set_day_sky(
        &mut self,
        terms: Option<crate::day_sky::DaySkyTerms>,
    ) -> Result<(), RenderError>;

    /// One of the images the day's sky is drawn from, `width * height` RGBA8
    /// texels. Kept while the renderer lives; submits and waits.
    ///
    /// # Errors
    ///
    /// [`RenderError::TextureSizeMismatch`] if `rgba` is not that long,
    /// [`RenderError::Vulkan`] for an upload failure.
    fn set_day_image(
        &mut self,
        image: crate::day_sky::DayImage,
        size: (u32, u32),
        rgba: &[u8],
    ) -> Result<(), RenderError>;

    /// How many of the [`crate::day_sky::DAY_IMAGES`] it holds.
    fn day_images(&self) -> usize {
        self.world_layer().day_images.held()
    }

    /// The client's death tint this frame
    /// ([`crate::post::PostTint`]), `None` off.
    fn set_post_tint(&mut self, tint: Option<crate::post::PostTint>);

    /// Day and Night's finish from the next frame on
    /// ([`crate::day_finish::DayFinish`]) and the glow that it lays over,
    /// `None` off.
    fn set_day_finish(&mut self, finish: Option<crate::day_finish::DayFinish>);

    /// The client's motion blur this frame
    /// ([`crate::post::PostMotionBlur`]), `None` off.
    fn set_post_motion_blur(&mut self, blur: Option<crate::post::PostMotionBlur>);

    /// The client's distortion this frame
    /// ([`crate::post::PostDistort`]), `None` off.
    fn set_post_distort(&mut self, distort: Option<crate::post::PostDistort>);

    /// The prop and foliage scene, `None` on a window's colour-only path.
    fn world_scene(&mut self) -> Option<&mut Scene> {
        self.world_parts().1
    }

    /// The map's post grey (`eden-client`'s `map_content::sky::post_grey`), or `None`
    /// for no quad. Drawn over the world every frame; ignored on a window
    /// with no scene.
    fn set_post_grey(&mut self, grey: Option<u8>) {
        self.world_parts().0.set_post_grey(grey);
    }

    /// Sets the camera and control word the **next** frame draws the terrain
    /// with: a field assignment (the camera is a push constant).
    ///
    /// `options.x` selects textured over flat and **`options.y` selects the
    /// three-layer blend over layer 0 alone**. The map's environment is kept:
    /// it belongs to the map, and this is called on every drag.
    fn set_terrain_view(&mut self, camera: CameraRelative, options: [f32; 4]) {
        let view = &mut self.world_parts().0.terrain_view;
        view.camera = camera;
        view.options = options;
    }

    /// Sets the terrain environment the **next** frame draws with: the map's
    /// own sun, ambient and fog, from its `Environment` chunk. A load-time
    /// call, beside [`WorldFrame::load_terrain`]: the client authors one sun per map
    /// (`eden_assets::map::sky::GlobalRecord::sun_angle_raw`).
    ///
    /// **The fog colour here must be the same one [`WorldFrame::set_sky_view`]
    /// is given** (both from one `MapSky::haze_color`), or the horizon seams.
    fn set_terrain_environment(&mut self, env: crate::light::TerrainEnv) {
        self.world_parts().0.terrain_view.env = env;
    }

    /// Turns the sun of [`WorldFrame::set_terrain_environment`] alone: what the
    /// shadows and the ground take from the next frame on. The props keep the
    /// direction of their own light.
    fn set_sun_direction(&mut self, travel: [f32; 3]) {
        let env = &mut self.world_parts().0.terrain_view.env;
        *env = env.with_sun_direction(travel);
    }

    /// Binds the map's baked terrain lightmap — the plates that carry all of
    /// the game's terrain relief — after [`WorldFrame::load_terrain`]; the grass
    /// samples the same plate. A no-op with no terrain loaded.
    ///
    /// # Errors
    ///
    /// As `TerrainPass::set_lightmap`.
    fn set_terrain_lightmap(
        &mut self,
        array: &crate::terrain::lightmap::LightmapArray,
    ) -> Result<(), RenderError> {
        let (world, scene) = self.world_parts();
        world.set_terrain_lightmap(scene, array)
    }

    /// New pictures for the
    /// loaded terrain's tile palette, without a map load. No terrain, nothing.
    ///
    /// # Errors
    ///
    /// As `TerrainScene::set_tiles`.
    fn set_terrain_tiles(&mut self, tiles: &[TileLevels]) -> Result<(), RenderError> {
        self.world_parts().0.set_terrain_tiles(tiles)
    }

    /// Binds the map's terrain shiny pass (`crate::terrain::shiny`), after
    /// [`WorldFrame::load_terrain`]. A no-op with no terrain loaded.
    ///
    /// # Errors
    ///
    /// As `TerrainPass::set_shiny`.
    fn set_terrain_shiny(
        &mut self,
        desc: &crate::terrain::shiny::TerrainShinyDesc,
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_terrain_shiny(desc)
    }

    /// The map's lamps (`LITE`, creation order) for the ground, after
    /// [`WorldFrame::load_terrain`]: each chunk takes the point lights whose
    /// range overlaps it (`TerrainScene::set_map_lights`). A no-op with no
    /// terrain loaded.
    ///
    /// # Errors
    ///
    /// As `TerrainPass::set_map_lights`.
    fn set_terrain_map_lights(
        &mut self,
        lights: &[crate::light::OmniLight],
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_terrain_map_lights(lights)
    }

    /// Binds the map's atmosphere ramp. A no-op with no sky loaded.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_ramp`](crate::sky::SkyPass::set_ramp).
    fn set_sky_ramp(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), RenderError> {
        self.world_parts().0.set_sky_ramp(width, height, rgba)
    }

    /// Binds the map's cloud layer. A no-op with no sky loaded.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_cloud`](crate::sky::SkyPass::set_cloud).
    fn set_sky_cloud(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), RenderError> {
        self.world_parts().0.set_sky_cloud(width, height, rgba)
    }

    /// Binds the map's cloud layer 2: the cloud shell draws from here on. A
    /// no-op with no sky loaded.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::set_cloud_shell`](crate::sky::SkyPass::set_cloud_shell).
    fn set_sky_cloud_shell(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .set_sky_cloud_shell(width, height, rgba)
    }

    /// As [`SkyPass::add_texture`](crate::sky::SkyPass::add_texture). A no-op
    /// with no sky loaded.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::add_texture`](crate::sky::SkyPass::add_texture).
    fn add_sky_texture(
        &mut self,
        key: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .add_sky_texture(key, width, height, rgba)
    }

    /// As [`SkyPass::select`](crate::sky::SkyPass::select). A no-op with no
    /// sky loaded.
    ///
    /// # Errors
    ///
    /// As [`SkyPass::select`](crate::sky::SkyPass::select).
    fn select_skies(
        &mut self,
        skies: [Option<crate::sky::SkySelect>; 2],
    ) -> Result<(), RenderError> {
        self.world_parts().0.select_skies(skies)
    }

    /// Binds the map's sun texture. A no-op with no sun loaded.
    ///
    /// # Errors
    ///
    /// As [`SunPass::set_texture`](crate::sky::SunPass::set_texture).
    fn set_sun_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), RenderError> {
        self.world_parts().0.set_sun_texture(width, height, rgba)
    }

    /// Drops the sun sprite (the blended sky has none), keeping the sky.
    fn clear_sun(&mut self) {
        self.world_parts().0.clear_sun();
    }

    /// Drops the loaded sky, freeing its shell and its textures.
    fn clear_sky(&mut self) {
        self.world_parts().0.clear_sky();
    }

    /// Sets what the **next** frame draws the sky with: push constants only.
    /// `frame.view_proj` must be the **same** camera-at-the-origin matrix the
    /// terrain is given, or the horizon does not line up with the ground.
    fn set_sky_view(&mut self, frame: SkyFrame) {
        self.world_parts().0.set_sky_view(frame);
    }

    /// Sets what the next frame draws the cloud sheets with.
    fn set_cloud_sheet_view(&mut self, frames: crate::sky::SheetFrames) {
        self.world_parts().0.set_cloud_sheet_view(frames);
    }

    /// Binds the map's pattern layer. A no-op with no water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_pattern`](crate::water::WaterPass::set_pattern).
    fn set_water_pattern(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_water_pattern(width, height, rgba)
    }

    /// Binds the map's du/dv perturbation layer. A no-op with no water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_perturb`](crate::water::WaterPass::set_perturb).
    fn set_water_perturb(&mut self, texture: Option<(u32, u32, &[u8])>) -> Result<(), RenderError> {
        self.world_parts().0.set_water_perturb(texture)
    }

    /// Loads technique 1's noise frames (32, frame order). A no-op with no
    /// water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_noise`](crate::water::WaterPass::set_noise).
    fn set_water_noise(&mut self, frames: &[(u32, u32, &[u8])]) -> Result<(), RenderError> {
        self.world_parts().0.set_water_noise(frames)
    }

    /// Uploads the map's shore foam ribbons onto the water pass; they draw in
    /// band 6, after the band-5 scene draws (`world_order`). A no-op with no
    /// water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_shore`](crate::water::WaterPass::set_shore).
    fn set_water_shore(
        &mut self,
        shore: Option<&crate::water::shore::ShoreUpload<'_>>,
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_water_shore(shore)
    }

    /// Drops the loaded water, freeing its disc and its pattern.
    fn clear_water(&mut self) {
        self.world_parts().0.clear_water();
    }

    /// Sets what the **next** frame draws the water with: a **per-frame**
    /// call (`plane_z` and `time` make the surface move). `frame.view_proj`
    /// must be the terrain's and the sky's camera-at-the-origin matrix, and
    /// `frame.camera` the eye it was built at.
    fn set_water_view(&mut self, frame: WaterFrame) {
        self.world_parts().0.set_water_view(frame);
    }

    /// Draws no water, and no reflection, until the next
    /// [`WorldFrame::set_water_view`]: the surface stays loaded. The client's
    /// per-frame gate (the water advance draws nothing while the
    /// blended record's two alphas are 0).
    fn hide_water(&mut self) {
        self.world_parts().0.hide_water();
    }

    /// The water reflection's mirrored sky frame; `None`
    /// draws no reflection.
    fn set_water_reflection_view(&mut self, frame: Option<SkyFrame>) {
        self.world_parts().0.set_water_reflection_view(frame);
    }

    /// The mirrored eye the reflection draws the terrain from; `None` reflects
    /// the sky only.
    fn set_water_reflection_eye(&mut self, eye: Option<[f32; 3]>) {
        self.world_parts().0.set_water_reflection_eye(eye);
    }

    /// The mirrored eye and target, and the sea's world z, the reflection
    /// draws the placed props from; `None` reflects no props.
    fn set_water_reflection_props(&mut self, props: Option<(crate::ScenePose, f32)>) {
        self.world_parts().0.set_water_reflection_props(props);
    }

    /// Rewrites the water's two colours. A no-op with no water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_colours`](crate::water::WaterPass::set_colours).
    fn set_water_colours(
        &mut self,
        pattern: [f32; 4],
        absorption: [f32; 4],
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_water_colours(pattern, absorption)
    }

    /// Rewrites the water's haze. A no-op with no water loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_fog`](crate::water::WaterPass::set_fog).
    fn set_water_fog(
        &mut self,
        fog_params: [f32; 4],
        fog_colour: [f32; 4],
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_water_fog(fog_params, fog_colour)
    }

    /// The light on the shore foam
    /// ([`WaterPass::set_shore_light`](crate::water::WaterPass::set_shore_light)).
    /// A no-op with no water or no shore loaded.
    ///
    /// # Errors
    ///
    /// As [`WaterPass::set_shore_light`](crate::water::WaterPass::set_shore_light).
    fn set_shore_light(&mut self, tint: [f32; 3], ambient: [f32; 3]) -> Result<(), RenderError> {
        self.world_parts().0.set_shore_light(tint, ambient)
    }

    /// OURS: Day and Night's water instead of the client's, `None` for the
    /// client's; a no-op with no water loaded. The first call builds its
    /// pipeline.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline, buffer or set failure.
    fn set_day_water(
        &mut self,
        terms: Option<crate::day_water::DayWater>,
    ) -> Result<(), RenderError> {
        self.world_parts().0.set_day_water(terms)
    }

    /// OURS: the rain on the water ([`crate::water::WaterPass::set_rain`]);
    /// a no-op with no water loaded.
    ///
    /// # Errors
    ///
    /// As [`crate::water::WaterPass::set_rain`].
    fn set_water_rain(&mut self, rain: f32) -> Result<(), RenderError> {
        self.world_parts().0.set_water_rain(rain)
    }

    /// Uploads one selection-ring image (`.dat` 9091 for
    /// [`RingImage::Spin`], 9089 for `Pulse`), RGBA8. Once per session; a
    /// no-op on a window with no scene.
    ///
    /// # Errors
    ///
    /// As [`crate::select_ring::SelectRingPass::set_image`].
    fn set_ring_image(
        &mut self,
        image: RingImage,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .set_ring_image(image, width, height, rgba)
    }

    /// The rings the **next** frame draws, and the overlay clock
    /// ([`crate::select_ring::RingClock::seconds`]). Empty draws none; a
    /// no-op on a window with no scene.
    fn set_selection_rings(&mut self, rings: &[SelectionRing], time: f32) {
        self.world_parts().0.set_selection_rings(rings, time);
    }

    /// The prop planes a ring on a prop plane is drawn on
    /// ([`crate::select_ring::SelectRingPass::set_planes`]); a no-op on a
    /// window with no scene. Returns the triangles kept.
    fn set_ring_planes(&mut self, planes: Vec<(u32, Vec<[f32; 3]>)>) -> usize {
        self.world_parts().0.set_ring_planes(planes)
    }

    /// The footprints the **next** frame draws: `eden_client::footprints`'
    /// vertices as bytes (`crate::footprints::VERTEX_STRIDE` each) and their
    /// triangles. Empty draws none; a no-op on a window with no scene.
    fn set_footprints(&mut self, vertices: &[u8], indices: &[u32]) {
        self.world_parts().0.set_footprints(vertices, indices);
    }

    /// The footprints' normal maps, one per style layer (layer 0 the client's
    /// `.dat 191423`), RGBA8 of one extent; a no-op with no scene.
    ///
    /// # Errors
    ///
    /// As [`crate::footprints::FootprintPass::set_normal_maps`].
    fn set_footprint_normal_maps(
        &mut self,
        width: u32,
        height: u32,
        layers: &[&[u8]],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .set_footprint_normal_maps(width, height, layers)
    }

    /// The blob image of the client's character shadows
    /// (`.dat` 9087), RGBA8; a no-op on a window with no scene.
    ///
    /// # Errors
    ///
    /// As [`crate::agent_shadow::AgentShadowPass::set_blob_image`].
    fn set_agent_shadow_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .set_agent_shadow_image(width, height, rgba)
    }

    /// The character shadows and silhouettes the **next**
    /// frame draws (`crate::agent_shadow`), the pool's texture side; a no-op
    /// on a window with no scene.
    fn set_agent_shadows(
        &mut self,
        shadows: &[crate::agent_shadow::AgentShadow],
        silhouettes: &[crate::agent_shadow::Silhouette],
        tile_side: u32,
    ) {
        self.world_parts()
            .0
            .set_agent_shadows(shadows, silhouettes, tile_side);
    }

    /// Uploads one agent-marker image (`.dat` 95099 for
    /// [`MarkerTexture::Bar`], 104587 for `Arrow`), RGBA8. Once per session;
    /// a no-op on a window with no scene.
    ///
    /// # Errors
    ///
    /// As [`crate::agent_markers::AgentMarkerPass::set_image`].
    fn set_marker_image(
        &mut self,
        image: MarkerTexture,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world_parts()
            .0
            .set_marker_image(image, width, height, rgba)
    }

    /// The agents' bars and arrows the **next** frame draws, in this order
    /// (far to near, each bar then its arrow). Empty draws none; a no-op on a
    /// window with no scene.
    fn set_agent_markers(&mut self, draws: &[MarkerDraw<'_>]) {
        self.world_parts().0.set_agent_markers(draws);
    }

    /// The shadow mode in force, `EDEN_SHADOWS`' before a window's first map.
    #[must_use]
    fn shadow_mode(&self) -> crate::shadow::settings::ShadowMode {
        self.world_layer().shadow_mode()
    }

    /// Whether living agents cast into the sun's shadow map.
    #[must_use]
    fn agents_cast(&self) -> bool {
        self.world_layer().agents_cast()
    }

    /// The shadow map there is: its mode and its side in texels. `None`
    /// before a window's first map.
    #[must_use]
    fn shadow_map(&self) -> Option<(crate::shadow::settings::ShadowMode, u32)> {
        self.world_layer().shadow_map()
    }

    /// The sun shadow's softening
    /// ([`crate::shadow::ShadowMap::set_weather`]); no map, nothing.
    fn set_shadow_weather(&mut self, weather: crate::shadow::ShadowWeather) {
        self.world_parts().0.set_shadow_weather(weather);
    }

    /// How far the sun's shadows go
    /// ([`crate::shadow::ShadowMap::set_reach`]); no map, nothing.
    fn set_shadow_reach(&mut self, reach: Option<crate::shadow::ShadowReach>) {
        self.world_parts().0.set_shadow_reach(reach);
    }

    /// Keeps the precipitation occlusion map while `on`
    /// ([`crate::shadow::ShadowMap::set_occlusion`]); no map, nothing.
    ///
    /// # Errors
    ///
    /// As [`crate::shadow::ShadowMap::set_occlusion`].
    fn set_occlusion(&mut self, on: bool) -> Result<(), RenderError> {
        let (world, scene) = self.world_parts();
        world.set_occlusion(scene, on)
    }

    /// The weather's levels on surfaces
    /// ([`crate::shadow::ShadowMap::set_surface_terms`]); no map, nothing.
    fn set_surface_terms(&mut self, terms: crate::shadow::surface::SurfaceTerms) {
        self.world_parts().0.set_surface_terms(terms);
    }

    /// The light of fires on the ground and on models; `None` draws them
    /// without ([`crate::shadow::ShadowMap::set_point_lights`]). No map,
    /// nothing.
    ///
    /// # Errors
    ///
    /// The receivers' `set_shadow`, when the light came or went.
    fn set_point_lights(
        &mut self,
        lights: Option<crate::point_lights::PointLights>,
    ) -> Result<(), RenderError> {
        let (world, scene) = self.world_parts();
        world.set_point_lights(scene, lights)
    }

    /// The soft edges of the sun's shadows on the ground and on models
    /// ([`crate::shadow::ShadowMap::set_soft`]). No map, nothing.
    ///
    /// # Errors
    ///
    /// The receivers' `set_shadow`, when they came or went.
    fn set_soft_shadows(&mut self, soft: Option<[f32; 2]>) -> Result<(), RenderError> {
        let (world, scene) = self.world_parts();
        world.set_soft_shadows(scene, soft)
    }

    /// Builds the shadow map if there is none yet, as the first
    /// [`WorldFrame::load_terrain`] does.
    ///
    /// # Errors
    ///
    /// As [`crate::WindowUi::set_shadow_mode`].
    #[doc(hidden)]
    fn ensure_shadow(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    /// Before the ground and the parts of a map are loaded: its frames will be
    /// drawn with `coming`, so what the load builds is what they draw with. The
    /// first frame sets the lights, the edges and the finish themselves.
    ///
    /// # Errors
    ///
    /// The shadow map's, on a window's first map, and the receivers'
    /// `set_shadow`.
    fn expect_day(&mut self, coming: ComingDay) -> Result<(), RenderError> {
        self.ensure_shadow()?;
        // Lights that are none, and edges of any width, choose the pipelines.
        self.set_point_lights(coming.fires.then(PointLights::default))?;
        self.set_soft_shadows(coming.soft.then_some([1.0; 2]))?;
        if let Some(shadow) = self.world_parts().0.shadow.as_mut() {
            shadow.finish_paints = coming.paints;
        }
        Ok(())
    }

    /// The occlusion maps' heights last read back, the fine
    /// map's first.
    #[must_use]
    fn occlusion_heights(&self) -> Vec<std::sync::Arc<crate::shadow::occlusion::OcclusionHeights>> {
        self.world_layer().occlusion_heights()
    }
}
