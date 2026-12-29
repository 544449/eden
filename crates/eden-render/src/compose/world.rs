//! The map's world layers on a [`WindowUi`]: terrain, the sun shadow, sky,
//! sun and water, each loaded once per map and aimed per frame. The setters
//! shared with `OffscreenMap` are [`WorldFrame`]'s defaults; this file holds
//! the window's loaders and what only a window has.

use vulkano::render_pass::Subpass;

use super::WindowUi;
use crate::{
    error::RenderError, scene::Scene, terrain::pass::TerrainScene, water::WaterShading,
    world_frame::WorldFrame, world_layer::WorldLayer,
};

impl WorldFrame for WindowUi {
    fn world_parts(&mut self) -> (&mut WorldLayer, Option<&mut Scene>) {
        (&mut self.world, self.scene.as_mut())
    }

    fn world_layer(&self) -> &WorldLayer {
        &self.world
    }

    fn ensure_shadow(&mut self) -> Result<(), RenderError> {
        if self.scene.is_some() && self.world.shadow.is_none() {
            let mode = crate::shadow::settings::ShadowMode::from_env();
            self.set_shadow_mode(mode)?;
        }
        Ok(())
    }

    fn load_terrain(
        &mut self,
        mesh: &crate::terrain::TerrainMesh,
        tiles: &[crate::terrain::pass::TileLevels],
    ) -> Result<(), RenderError> {
        if self.scene.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        let subpass = self.subpass()?;
        self.world.ground_warm.wait_terrain();
        let mut terrain = TerrainScene::new(&self.device, &subpass, mesh, tiles)?;
        self.ensure_shadow()?;
        if let Some(shadow) = self.world.shadow.as_ref() {
            terrain.set_shadow(shadow)?;
        }
        self.world.terrain = Some(terrain);
        // A map load starts the env probe's schedule again.
        self.world.env_probe = None;
        // The selection ring is drawn on this ground's own triangles.
        if let Some(ring) = self.world.ring.as_mut() {
            let stats = ring.pass.set_ground(mesh);
            tracing::debug!(?stats, "selection ring ground");
        }
        Ok(())
    }

    fn load_sky(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        if self.scene.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        let subpass = self.subpass()?;
        self.world
            .load_sky(&self.device, &subpass, desc, vertices, indices)
    }

    fn load_cloud_sheet(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        (vertices, indices): (&[u8], &[u8]),
        sheets: &[crate::sky::SheetImages<'_>],
    ) -> Result<(), RenderError> {
        if self.scene.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        let subpass = self.subpass()?;
        self.world
            .load_cloud_sheet(&self.device, &subpass, desc, (vertices, indices), sheets)
    }

    fn load_sun(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
    ) -> Result<(), RenderError> {
        if self.scene.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        let subpass = self.subpass()?;
        self.world
            .load_sun(&self.device, &subpass, desc, vertices, indices)
    }

    fn load_water(
        &mut self,
        desc: eden_assets::model::MeshDesc,
        vertices: &[u8],
        indices: &[u8],
        shading: WaterShading,
    ) -> Result<(), RenderError> {
        if self.scene.is_none() {
            return Err(RenderError::NoDepthAttachment);
        }
        let subpass = self.subpass()?;
        self.world
            .load_water(&self.device, &subpass, desc, vertices, indices, shading)
    }

    fn set_air_fog(&mut self, terms: Option<crate::fog::FogTerms>) -> Result<(), RenderError> {
        // The subpass only where the pass is to be built and can be.
        let subpass = match (&terms, &self.world.fog, &self.scene) {
            (Some(_), None, Some(_)) => Some(self.subpass()?),
            _ => None,
        };
        let device = &self.device;
        self.world.set_air_fog(terms, || match subpass {
            Some(subpass) => crate::fog::FogPass::new(device, &subpass),
            None => Err(RenderError::NoDepthAttachment),
        })
    }

    fn set_day_sky(
        &mut self,
        terms: Option<crate::day_sky::DaySkyTerms>,
    ) -> Result<(), RenderError> {
        // As the air fog's.
        let subpass = match (&terms, &self.world.day_sky, &self.scene) {
            (Some(terms), sky, Some(_)) if !sky.as_ref().is_some_and(|sky| sky.is_for(terms)) => {
                Some(self.subpass()?)
            }
            _ => None,
        };
        let device = &self.device;
        self.world
            .set_day_sky(terms.as_ref(), |terms, images| match subpass {
                Some(subpass) => crate::day_sky::DaySkyPass::new(device, &subpass, terms, images),
                None => Err(RenderError::NoDepthAttachment),
            })
    }

    fn set_day_image(
        &mut self,
        image: crate::day_sky::DayImage,
        size: (u32, u32),
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        self.world.set_day_image(&self.device, image, (size, rgba))
    }

    /// The world then draws into its own image and the first draw of the UI
    /// pass is the tint combine; ignored on a window
    /// with no world.
    fn set_post_tint(&mut self, tint: Option<crate::post::PostTint>) {
        if let Some(aa) = self.aa.as_mut() {
            aa.desat = tint;
        }
    }

    /// As the tint, in the same draw; ignored on a window with no world.
    fn set_day_finish(&mut self, finish: Option<crate::day_finish::DayFinish>) {
        if let Some(aa) = self.aa.as_mut() {
            aa.finish = finish;
            self.world
                .set_glow(crate::day_finish::DayFinish::glows(finish.as_ref()));
            if let Some(shadow) = self.world.shadow.as_mut() {
                shadow.finish_paints = finish.is_some_and(|finish| finish.paint.is_some());
            }
        }
    }

    /// The world then draws into its own image, which takes the blur before
    /// FXAA and the tint; ignored on a window
    /// with no world.
    fn set_post_motion_blur(&mut self, blur: Option<crate::post::PostMotionBlur>) {
        if let Some(aa) = self.aa.as_mut() {
            aa.motion_blur = blur;
        }
    }

    /// As the motion blur: the world's own image takes it, after the blur.
    fn set_post_distort(&mut self, distort: Option<crate::post::PostDistort>) {
        if let Some(aa) = self.aa.as_mut() {
            aa.distort = distort;
        }
    }
}

impl WindowUi {
    /// Rebuilds the sun shadow map in `mode` and rebinds it to the terrain,
    /// the props and the shore foam (the viewer's *Shadows* combo). Rebuilt rather than kept
    /// three ways: the dynamic map is 64 MB.
    ///
    /// # Errors
    ///
    /// As `ShadowMap::new` and the receivers' `set_shadow`.
    pub fn set_shadow_mode(
        &mut self,
        mode: crate::shadow::settings::ShadowMode,
    ) -> Result<(), RenderError> {
        let settings = crate::shadow::settings::ShadowSettings::from_env();
        self.set_shadow_map(mode, settings.size)
    }

    /// [`WindowUi::set_shadow_mode`] with a map of `size` texels a side.
    ///
    /// # Errors
    ///
    /// As [`WindowUi::set_shadow_mode`].
    pub fn set_shadow_map(
        &mut self,
        mode: crate::shadow::settings::ShadowMode,
        size: u32,
    ) -> Result<(), RenderError> {
        let settings = crate::shadow::settings::ShadowSettings {
            size,
            ..crate::shadow::settings::ShadowSettings::from_env()
        };
        let mut shadow = crate::shadow::ShadowMap::new(&self.device, mode, settings)?;
        // A window never builds a caster pipeline inside a frame.
        shadow.set_async_pipelines(true);
        shadow.set_keep_far(true);
        self.world.replace_shadow(self.scene.as_mut(), shadow)?;
        // A new map's caster pipelines, built now rather than by the next
        // record.
        self.prepare_pipelines()?;
        Ok(())
    }

    /// The world's subpass, which every pass built after construction needs:
    /// the MSAA world pass's under MSAA (`compose::aa`), else subpass 0 of
    /// this window's render pass.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the render pass declares no subpass 0.
    fn subpass(&self) -> Result<Subpass, RenderError> {
        self.world_subpass()
    }

    /// Drops the loaded terrain, freeing its tile array and vertex buffers.
    pub fn clear_terrain(&mut self) {
        self.world.terrain = None;
        if let Some(ring) = self.world.ring.as_mut() {
            ring.pass.clear_ground();
        }
    }

    /// Whether a terrain is loaded and will be drawn.
    #[must_use]
    pub fn has_terrain(&self) -> bool {
        self.world.terrain.is_some()
    }

    /// Whether a sun sprite is loaded and will be drawn.
    #[must_use]
    pub fn has_sun(&self) -> bool {
        self.world.sky.as_ref().is_some_and(|sky| sky.sun.is_some())
    }

    /// Whether water is loaded and will be drawn.
    #[must_use]
    pub fn has_water(&self) -> bool {
        self.world.water.is_some()
    }
}
