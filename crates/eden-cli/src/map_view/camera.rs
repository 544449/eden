//! The map view's camera (`map_view`): the orbit the input
//! steers, the double-click glide, and the one matrix every pass takes.
//!
//! Eden-original.

use super::MapView;
use super::upload::aim_map;

/// The window's opening camera from `EDEN_CAMERA` /
/// `EDEN_CAMERA_EYE`, read with the shot path's parse
/// (`map_shot::shot_camera`), so a window run opens at a named view as a
/// headless shot does; `None` unset or unparsable (reported). Its `fov_y`
/// is not taken: the window keeps its own.
pub(super) fn env_orbit() -> Option<eden_render::controls::Orbit> {
    let read = |name: &str| std::env::var_os(name).map(|raw| raw.to_string_lossy().into_owned());
    let camera = match crate::map_shot::shot_camera(
        read(crate::map_shot::CAMERA_ENV).as_deref(),
        read(crate::map_shot::CAMERA_EYE_ENV).as_deref(),
    ) {
        Ok(camera) => camera?,
        Err(error) => {
            crate::report(&format_args!("window camera: {error}; the map's own view"));
            return None;
        }
    };
    crate::map_controls::map_basis()
        .and_then(|basis| {
            eden_render::controls::Orbit::new(
                basis,
                camera.focus,
                camera.yaw,
                camera.pitch,
                camera.distance,
            )
        })
        .ok()
}

impl MapView {
    /// The gameplay camera `(eye, focus, fov)` a cinematic captures
    /// (the UI camera query): the held one while a cinematic has the view.
    pub(super) fn gameplay_camera(&self) -> ([f32; 3], [f32; 3], f32) {
        let held = self.cinematic_hold.map(|(o, fov)| (Some(o), fov));
        let (orbit, fov) = held.unwrap_or((self.orbit, self.fov_y));
        orbit.map_or(([0.0, -1.0, 0.0], [0.0; 3], fov), |o| {
            (o.eye(), o.focus(), fov)
        })
    }

    /// The cinematic control's advance: while a cinematic plays, the view is its
    /// camera (the gameplay orbit and field of view held); when it ends,
    /// they are handed back (the controller reset). Returns whether it moved
    /// the view.
    pub(super) fn cinematic_camera_frame(&mut self) -> bool {
        let content = self.content.as_ref();
        // The agent's height (scale × the bound-1 cylinder's `top − bottom`,
        // set with its model and its scale) is the tag view's `height`. Built
        // only when the cinematic asks for one.
        let tags = std::cell::OnceCell::new();
        let height = |agent: u16| {
            tags.get_or_init(|| crate::agent_view::selection::tag_view(content))
                .as_ref()?
                .agents
                .iter()
                .find(|a| a.id == u32::from(agent))
                .map(|a| a.height)
        };
        let (camera, shakes) = self
            .overlay
            .as_mut()
            .and_then(|overlay| {
                overlay.with_content(|ui: &mut crate::world_ui::WorldUi, _, _| {
                    let camera = ui.cinematic_camera(
                        &|agent| crate::agent_view::api::agent_point(content, u32::from(agent)),
                        &height,
                        &|xy| crate::agent_view::api::terrain_altitude(content, xy),
                    );
                    (camera, ui.take_cinematic_shakes())
                })
            })
            .unwrap_or_default();
        // Statements 21 / 22 write the camera manager's
        // one shake (the follow camera's), which keeps running after the
        // cinematic; its offset this frame is the cinematic view's too, so a
        // `StoC 69` shake shakes the cinematic as in the client.
        crate::agent_view::input::camera_shakes(content, &shakes);
        let shake = crate::agent_view::input::camera_shake_offset(content);
        let camera = camera.map(|(mut eye, mut look, fov)| {
            if let Some(o) = shake {
                for ((e, l), d) in eye.iter_mut().zip(look.iter_mut()).zip(o) {
                    *e += d;
                    *l += d;
                }
            }
            (eye, look, fov)
        });
        match (camera, self.cinematic_hold) {
            (Some((eye, look, fov)), held) => {
                let Some(orbit) = held.map(|h| h.0).or(self.orbit) else {
                    return false;
                };
                if held.is_none() {
                    self.cinematic_hold = Some((orbit, self.fov_y));
                }
                if let Ok(cinematic) =
                    eden_render::controls::Orbit::from_eye(orbit.basis(), eye, look)
                {
                    self.orbit = Some(cinematic);
                    self.fov_y = fov;
                }
                true
            }
            (None, Some((orbit, fov))) => {
                self.orbit = Some(orbit);
                self.fov_y = fov;
                self.cinematic_hold = None;
                true
            }
            (None, None) => false,
        }
    }

    /// The viewport the camera and the input mapping share.
    fn viewport(&self) -> Option<eden_render::controls::Viewport> {
        crate::map_controls::viewport_at([self.size.width, self.size.height], self.fov_y).ok()
    }

    /// Applies one frame of input to the orbit, and returns whether it moved.
    ///
    /// **Everything about what the input MEANS is in
    /// [`crate::map_controls::steer_orbit`]**, which
    /// `crate::explorer` calls too. This is the call site and nothing else:
    /// the pose it owns, the viewport it measures, and the tuning it picks.
    ///
    /// The implementation this replaced read `egui::RawInput` directly and was
    /// **dead in two directions at once** -- see `steer_orbit`'s docs for the
    /// measurement.
    pub(super) fn steer(&mut self, ctx: &egui::Context, response: &egui::Response) -> bool {
        // **The viewport is the WINDOW's, not the response's**, and that is
        // deliberate rather than an oversight to tidy. The 3D is drawn across
        // the whole surface with the panels laid over it, so the aspect the
        // camera is built with is the window's; the response's rect is only
        // where the pointer has to be for a gesture to count. Measured
        // 1024x768 window, 764x703 response. Using the smaller
        // extent here would make the drag-to-angle mapping disagree with the
        // matrix `aim` builds from the same orbit.
        let (Some(orbit), Some(viewport)) = (self.orbit, self.viewport()) else {
            return false;
        };
        let Some(moved) = crate::map_controls::steer_orbit(
            ctx,
            response,
            &orbit,
            &viewport,
            // **Not `Tuning::default()`.** Its `min_distance` is a denormal
            // guard at 1.0 world unit, and every speed here is a fraction of
            // the arm, so the default floor turns into a wheel that stops
            // moving the camera. `map_tuning` bounds the arm by the frustum.
            &crate::map_controls::map_tuning(),
        ) else {
            return false;
        };
        self.orbit = Some(moved);
        true
    }

    /// Hands both passes **one matrix**, computed once.
    ///
    /// # This is the invariant, not a convenience
    ///
    /// The terrain takes a `view_proj`; `Scene` takes an eye and a target and
    /// builds its own. They agree only because every input agrees: the same
    /// `up` and field of view, the same aspect from the same extent, and a
    /// same near/far pair — [`eden_render::camera::CLIENT_NEAR_FAR`], which
    /// both sides read instead of fitting one.
    ///
    /// Get it wrong and the ground and the props are drawn from two
    /// viewpoints, which reads as a decode fault rather than a camera one and
    /// sends whoever debugs it into the wrong crate.
    pub(super) fn aim(&mut self) {
        self.weather_inputs();
        self.day_inputs();
        let (Some(orbit), Some(viewport)) = (self.orbit.as_ref(), self.viewport()) else {
            return;
        };
        let (Some(content), Some(renderer)) = (self.content.as_ref(), self.renderer.as_mut())
        else {
            return;
        };
        // The session's reflected-agents gate.
        self.clock.reflect_agents = self.maps_hud.reflect_agents();
        aim_map(content, orbit, &viewport, &mut self.clock, renderer);
        let finish = self.clock.day.finish(&self.clock.weather.applied());
        eden_render::WorldFrame::set_day_finish(renderer, finish);
    }

    /// The world UI's weather inputs to the clock before
    /// the frame ticks it (`crate::map_weather`): the Options rows, the
    /// session's map and its `AreaInfo` row, the loading screen and the world
    /// map, and the typed `/weather` / `/climate`, whose lines go back to
    /// the chat (and a switched automatic weather to its Options row).
    /// Nothing without a world UI: the weather stays at its default, off.
    fn weather_inputs(&mut self) {
        let Some(inputs) = self.world_ui(|ui, _, _| ui.weather_inputs()) else {
            return;
        };
        let weather = &mut self.clock.weather;
        weather.set_rows(inputs.rows);
        if let Some((conditions, climates)) = inputs.edited {
            weather.set_document(conditions, climates);
        }
        weather.set_map(inputs.map, |map| {
            let (missions, _) = crate::ui_pregame::exe_tables();
            crate::map_weather::map_area(&missions, crate::maps_hud::map_tables(), map)
        });
        weather.set_view(inputs.loaded, inputs.world_map_shown);
        if let Some((name, on)) = &inputs.activate {
            weather.activate(name, *on);
        }
        let lines: Vec<String> = inputs
            .commands
            .iter()
            .flat_map(|command| weather.command(command))
            .collect();
        // "follow map" and the forced climate back
        // to their rows when the state differs (a command, a box ticked).
        let (follow, forced) = weather.rows_back();
        let back = (follow != inputs.rows.auto_weather || forced != inputs.rows.climate)
            .then_some((follow, forced));
        let showing = weather.showing();
        self.world_ui(|ui, _, _| ui.weather_showing(showing));
        if lines.is_empty() && back.is_none() {
            return;
        }
        self.world_ui(|ui, _, _| ui.weather_answered(&lines, back));
    }

    /// The world UI's Day and Night inputs to the clock (`crate::day_clock`):
    /// the Options rows and the session's map, and the clock rows a change
    /// moves back to the options. Nothing without a world UI: no day, or a
    /// shot's.
    pub(super) fn day_inputs(&mut self) {
        let own = (self.clock.day.map_sun(), self.clock.day.canopy);
        let Some((inputs, lights, (shadows, loading))) = self.world_ui(|ui, _, _| {
            ui.day_own(own);
            (ui.day_inputs(), ui.light_settings(), ui.shadow_inputs())
        }) else {
            return;
        };
        self.clock.lights.set(lights);
        self.clock.day.shadows.set(shadows, loading);
        let pause = self.clock.pause();
        if let Some(rows) = self.clock.day.set(inputs, pause)
            && let Some(stored) = self.world_ui(|ui, _, _| ui.day_answered(rows))
        {
            self.clock.day.adopt(stored);
        }
    }

    /// One frame of the double-click glide, and whether it moved the orbit.
    ///
    /// Three steps across frames: a double click asks the renderer for the
    /// depth under the cursor, the texel arrives a frame or two later and is
    /// unprojected through the pose that drew it, and the orbit then eases onto
    /// that point. See [`crate::map_controls::ClickGlide`].
    pub(super) fn glide_frame(
        &mut self,
        ctx: &egui::Context,
        steering: Option<&egui::Response>,
        moved: bool,
    ) -> bool {
        if let (Some(response), Some(orbit), Some(renderer)) =
            (steering, self.orbit, self.renderer.as_mut())
            && let Some(pixel) = self.glide.on_input(
                ctx,
                response,
                (&orbit, self.fov_y),
                renderer.extent(),
                moved,
            )
        {
            renderer.request_depth_pick(pixel);
        }
        if let (Some(renderer), Some(orbit)) = (self.renderer.as_mut(), self.orbit)
            && let Some(sample) = renderer.take_depth_pick()
            && !self
                .triage
                .as_mut()
                .is_some_and(|pending| pending.offer_depth(&sample))
        {
            let water_z = self
                .content
                .as_ref()
                .and_then(|c| c.water.as_ref())
                .map(|(water, _)| -water.base_height);
            self.glide
                .on_depth(sample.pixel, sample.extent, sample.depth, water_z, &orbit);
        }
        if let Some(pose) = self.glide.advance(crate::map_controls::frame_seconds(ctx)) {
            self.orbit = Some(pose);
            true
        } else {
            false
        }
    }
}
