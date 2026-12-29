//! The map view's load (`map_view`): a list click or a replay
//! leg loaded on a worker ([`map_load`]), polled each frame and installed on
//! the render thread; the *Shadows* row's rebuild; its progress, as the game
//! layer's loading screen or the bare viewer's line.
//!
//! A list click carries no server spawn, so it stands on one of the map's
//! authored start points ([`explorer_spawn`], from list 0).

use eden_ui::game::work;

use super::MapView;
use super::upload::upload_map;
use crate::map_load;
use crate::map_load::content::{MapAgentsFrom, MapContent, load_map_content_from};
pub(crate) use crate::map_load::spawn::{EXPLORER_START_ENV, explorer_spawn};
use crate::report;
use crate::ui_flow::session_world::SessionWorld;

impl MapView {
    /// The *Shadows* row: rebuilds the map in the new mode (it is 64 MB, so
    /// not three kept), between frames where nothing is in flight.
    pub(super) fn apply_shadow_request(&mut self) {
        self.apply_switches();
        // The list's "prop fade" row (`agent_view::animate`).
        if let Some(fade) = self.list.prop_fade_request.take() {
            self.set_occluder_fade(fade);
            report(&format_args!(
                "prop fade: {}",
                if fade { "on" } else { "off" }
            ));
        }
        // The list's "prop idle" row (`PropClock::set_offline_idle`).
        if let Some(idle) = self.list.prop_idle_request.take() {
            let changed = self.clock.props.set_offline_idle(idle);
            report(&format_args!(
                "prop idle: {} ({changed} props changed)",
                if idle { "on" } else { "off" }
            ));
        }
        self.list.prop_idle = self.clock.props.offline_idle();
        // The list's "physics: all props" row.
        if let Some(all) = self.list.physics_all_request.take() {
            self.physics_overlay_mut().all_props = all;
        }
        self.list.physics_all = self.physics_overlay_mut().all_props;
        // The list's viewer-wide particles / lightning rows.
        if let Some((kind, on)) = self.list.effects_request.take() {
            self.clock.props.set_effect_kind(kind, on);
            for row in &mut self.list.effects_on {
                if row.0 == kind {
                    row.2 = on;
                }
            }
        }
        // The list's "map lamps" row (`set_map_lamps`).
        if let Some(on) = self.list.map_lamps_request.take()
            && let (Some(content), Some(scene)) = (
                self.content.as_ref(),
                self.renderer
                    .as_mut()
                    .and_then(eden_render::WindowUi::scene),
            )
        {
            match crate::prop_lamps::set_map_lamps(scene, content, on) {
                Ok(()) => self.list.map_lamps = on,
                Err(error) => report(&format_args!(
                    "map lamps: {} refused: {}",
                    if on { "on" } else { "off" },
                    crate::map_frame::error_chain(&error)
                )),
            }
        }
        self.apply_shadow_map();
    }

    /// The shadow map: the player's own ([`super::list`]'s row, the options),
    /// or the one Day and Night draws in while the map has a day.
    fn apply_shadow_map(&mut self) {
        let request = self.list.shadow_request.take();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let settings = request.map(|_| eden_render::shadow::settings::ShadowSettings::from_env());
        let own = (
            request.unwrap_or(self.list.shadow),
            settings.map_or(self.list.shadow_size, |settings| settings.size),
        );
        let baked_only = crate::options::baked_shadows_only();
        let wanted = self.clock.day.shadow_map(own, baked_only);
        // Nothing to exchange before the first map.
        let drawn = eden_render::WorldFrame::shadow_map(renderer);
        let owed = crate::day_shadows::owes(&mut self.list.shadow_refused, drawn, wanted);
        if request.is_none() && !owed {
            return;
        }
        let (mode, size) = wanted;
        match renderer.set_shadow_map(mode, size) {
            Ok(()) => {
                self.list.shadow_refused = None;
                (self.list.shadow, self.list.shadow_size) = own;
                if let Some(settings) = settings {
                    self.list.shadow_far_half = settings.far_half;
                    self.list.ao_scale = super::list::ao_scale();
                    self.list.ao_on = eden_render::shadow::contact::ao_enabled();
                }
                report(&format_args!("shadows: {mode:?}, {size}²"));
            }
            Err(error) => {
                self.list.shadow_refused = Some(wanted);
                report(&format_args!(
                    "shadows: {mode:?} would not build: {}",
                    crate::map_frame::error_chain(&error)
                ));
            }
        }
    }

    /// The Options window's Eden graphics rows (`crate::options`), once per
    /// change: the shadow mode goes through the *Shadows* row's rebuild and
    /// the stage clamp into the scene; every other row's reader takes the
    /// new value itself (per frame, or at the next map load); a texture or
    /// terrain quality change, or the sky's switch, uploads the shown map again.
    fn apply_switches(&mut self) {
        let now = eden_render::switches::generation();
        if now == self.list.switches_seen {
            return;
        }
        self.list.switches_seen = now;
        let mode = eden_render::shadow::settings::ShadowMode::from_env();
        if mode != self.list.shadow {
            self.list.shadow_request = Some(mode);
        }
        // A new shadow map size rebuilds the map in its mode (and the far
        // cascades' resolution).
        let settings = eden_render::shadow::settings::ShadowSettings::from_env();
        if settings.size != self.list.shadow_size || settings.far_half != self.list.shadow_far_half
        {
            self.list.shadow_request.get_or_insert(self.list.shadow);
        }
        // So does the AO downscale (it rides the map).
        if super::list::ao_scale() != self.list.ao_scale {
            self.list.shadow_request.get_or_insert(self.list.shadow);
        }
        // And the AO's switch (baked or no shadows build
        // the prepass only while it is on).
        if eden_render::shadow::contact::ao_enabled() != self.list.ao_on {
            self.list.shadow_request.get_or_insert(self.list.shadow);
        }
        if let Some(scene) = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::scene)
        {
            scene.set_stage_clamp(eden_render::StageClamp::from_env());
        }
        // "Texture Quality", "Terrain Quality" and "Sky" are read at upload.
        self.reupload_if_stale();
    }

    /// Advances the map load by one frame's worth: starts installing a result
    /// that arrived last frame, takes the install one step ([`Install`]),
    /// starts a newly clicked map, and polls the worker.
    pub(super) fn apply_pending(&mut self) {
        if let Some(content) = self.arrived.take() {
            self.installing = Some(Install::new(content));
        }
        self.advance_install();
        self.start_pending();
        work::part("a load's start");
        // The finished worker is the install's; its screen stays up.
        if self.installing.is_none() {
            self.poll_loading();
        }
        self.feed_loading_screen();
        work::part("loading screen");
        self.poll_foliage();
        self.advance_foliage_fade();
        self.poll_waiting_parts();
        work::part("late foliage");
    }

    /// Starts loading the map the session, a leg or a list click asked for,
    /// cancelling any load it supersedes.
    fn start_pending(&mut self) {
        // **The leg strip is read first.** A leg carries a spawn and a list row
        // does not, so taking the list's click first would drop the one piece
        // of the capture this viewer exists to show.
        // A session's map change comes first: the server moved the player.
        let session_load = self.session_pending.is_some();
        let (file_id, spawn) = if let Some((entry, spec)) = self.session_pending.take() {
            self.loading_spec = spec;
            (entry.map_file_id, Some((entry.spawn[0], entry.spawn[1])))
        } else {
            let leg = self
                .replay
                .as_mut()
                .and_then(crate::replay::Capture::take_pending);
            let (file_id, spawn) = match leg {
                Some((_, leg)) => (leg.file_id, Some(leg.spawn)),
                None => match self.list.pending.take() {
                    // In a session only a detached view
                    // loads another map (the list shows only there).
                    Some(_) if self.session_world.is_some() && !self.detached() => return,
                    // The session's own map from the list is the way back:
                    // the shell loads it with the session's agents.
                    Some(file_id) if self.session_file == Some(file_id) => {
                        if self.away() {
                            self.set_detached(false);
                        }
                        return;
                    }
                    Some(file_id) => {
                        self.returning = false;
                        (file_id, None)
                    }
                    None => return,
                },
            };
            self.loading_spec = None;
            (file_id, spawn)
        };
        self.prepare_post();
        // **A second click supersedes the first.** The old worker is told to
        // stop and its channel is dropped, so whatever it still produces is
        // discarded rather than swapped in over the map just asked for.
        if let Some(old) = self.loading.take() {
            old.cancel();
        }
        // So is a map still going on screen.
        self.installing = None;
        // The shown map's late foliage is not the next map's.
        if let Some(old) = self.foliage_load.take() {
            old.cancel();
        }

        self.day_inputs();
        if let Some(renderer) = self.renderer.as_mut() {
            let drawn = eden_render::WorldFrame::shadow_mode(renderer);
            // As behind its loading screen, which shows from the next frame.
            let shadows = &mut self.clock.day.shadows;
            let (settings, loading) = (shadows.settings, shadows.loading());
            shadows.set(settings, true);
            let coming = super::upload::coming_day(&self.clock, drawn);
            self.clock.day.shadows.set(settings, loading);
            renderer.warm_ground(coming);
            prewarm(renderer, file_id);
        }

        let loaders = std::sync::Arc::clone(&self.loaders);
        let runtime = self.runtime.clone();
        // While the Effects window is open a map loads as its stage.
        let stage = self
            .list
            .effects_window
            .then(|| self.effects_window.take_stage_at());
        let agents = match stage {
            Some(at) if !session_load => MapAgentsFrom::Stage(at),
            _ => agents_from(
                session_load,
                self.session_world.as_ref(),
                MapAgentsFrom::synthetic_requested(),
            ),
        };
        // The next instance is often the same map file: its ground, props and
        // foliage are the shown map's.
        let shown = self
            .content
            .as_ref()
            .and_then(|content| content.decoded(file_id));
        let probe = self
            .renderer
            .as_ref()
            .map(eden_render::WindowUi::card_probe);
        crate::card_memory::CARD.ask(probe);
        report(&format_args!("map {file_id}: its load starts"));
        let spawned = map_load::Background::spawn(file_id, move |progress| {
            // A network-backed chain spawns its fetches on this runtime.
            let _entered = runtime.as_ref().map(tokio::runtime::Handle::enter);
            // Only a list click has no spawn: it stands on the map's own start.
            let spawn = spawn.or_else(|| explorer_spawn(file_id, &loaders.loader));
            crate::skill_feed::warm_exe_table();
            load_map_content_from(
                (file_id, shown),
                &loaders.loader,
                &loaders.surfaces,
                // After the map shows ([`MapView::start_foliage`]).
                None,
                spawn,
                agents,
                progress,
            )
        });
        match spawned {
            Ok(load) => {
                self.loading = Some(load);
                self.list.status = Some(format!("loading map {file_id}..."));
            }
            Err(error) => {
                self.list.status = Some(format!(
                    "map {file_id}: no loading thread could start: {error}"
                ));
            }
        }
    }

    /// Takes the worker's answer if it has one.
    ///
    /// A finished load is **held one frame** in [`MapView::arrived`] rather
    /// than installed here: the frame that finds it draws the bar at "GPU
    /// upload", and the next frame blocks on the upload.
    fn poll_loading(&mut self) {
        let Some(load) = self.loading.as_ref() else {
            return;
        };
        match load.poll() {
            map_load::Poll::Ready(Some(content)) => {
                load.progress
                    .begin(eden_client::load_progress::LoadStage::Upload, 0);
                self.arrived = Some(content);
            }
            map_load::Poll::Ready(None) => {
                let id = load.id;
                self.loading = None;
                self.map_load_failed(id, "the load failed, the log names the step");
            }
            map_load::Poll::Pending => {}
            map_load::Poll::Lost => {
                let id = load.id;
                self.loading = None;
                self.map_load_failed(id, "the loading thread stopped without an answer");
            }
        }
    }

    /// Map `file_id`'s load produced no map. The client never keeps the previous map:
    /// when a map fails to load it goes on with a default map. So the previous map's
    /// ground, props and environment are dropped here (walking on them walked a world
    /// that is not the server's), and the failure is said: the log and exit log (with the
    /// step, `crate::map_load::content::map_load_failed`), the map list's status and a
    /// chat line. Eden draws no default map: nothing.
    pub(super) fn map_load_failed(&mut self, file_id: u32, why: &str) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_terrain();
            if let Some(scene) = renderer.scene() {
                self.clock.prop_hover.forget(scene);
                scene.clear_map();
            }
        }
        self.clock.prop_lamps = crate::prop_lamps::PropLamps::default();
        self.content = None;
        let text = format!("Map {file_id} could not load ({why}); the previous map is not drawn.");
        report(&format_args!("{text}"));
        crate::exit_log::record(&format_args!("{text}"));
        self.world_ui(|ui, _, _| ui.eden_notice(&text));
        self.list.status = Some(text);
    }

    /// Takes the install one step, the frame's whole share of it; the last
    /// step closes the loading screen.
    fn advance_install(&mut self) {
        let Some(mut install) = self.installing.take() else {
            return;
        };
        let began = std::time::Instant::now();
        let step = install.step.name();
        let file_id = install.file_id;
        let next = self.install_step(&mut install);
        work::part(step);
        tracing::info!(
            file_id,
            step,
            ms = began.elapsed().as_secs_f64() * 1000.0,
            "map: install step"
        );
        if let Some(next) = next {
            install.step = next;
            self.installing = Some(install);
        } else {
            // The map is on screen: the worker's screen closes.
            self.loading = None;
            // A quality change during the install.
            self.reupload_if_stale();
            work::part("uploaded again");
        }
    }

    /// "Texture Quality" / "Terrain Quality" / "Sky" moved since the shown map was
    /// uploaded: its ground, sky, water and props go and upload again from
    /// the content it keeps, in this frame, as the client applies both at
    /// once. The agents keep their parts (their textures follow a Texture
    /// quality change in place, `crate::mod_swap`), the camera its place,
    /// each prop and the map its lamps' on / off.
    fn reupload_if_stale(&mut self) {
        let now = super::list::upload_settings();
        let (shown, installing) = (self.content.is_some(), self.installing.is_some());
        if !reupload_wanted(now, self.list.upload_settings, shown, installing) {
            return;
        }
        if let Some(scene) = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::scene)
        {
            self.clock.prop_hover.forget(scene);
            // Not `clear_map`: the agents' parts stay, and so do the textures
            // no part names but their particles draw.
            scene.clear_subject(eden_render::Subject::Props);
            scene.clear_subject(eden_render::Subject::Environment);
        }
        // The lamps as they were, switched again on the new parts.
        let lamps = self.clock.prop_lamps.keep(self.list.map_lamps);
        // The agents stay: their textures stay noted for the quality swap
        // (`crate::mod_swap`) past the upload's `forget`.
        let models = crate::scene_texture::models_of(&crate::scene_texture::uploaded().0);
        let file_id = self.content.as_ref().map_or(0, |content| content.file_id);
        let uploaded = self.load_content();
        crate::scene_texture::renote(&models);
        match uploaded {
            Ok(parts) => {
                report(&format_args!(
                    "map {file_id}: uploaded again for texture quality {} / terrain quality {} \
                     / sky {} ({parts} prop parts)",
                    now.0, now.1, now.2
                ));
                self.restore_lamps(lamps);
            }
            Err(error) => {
                self.list.map_lamps = true;
                self.note_failure(&error);
                // The next renderer takes the map whole (`load_content`).
                if error.is_device_lost() {
                    return;
                }
                let why = format!(
                    "its upload for the new texture quality failed: {}",
                    crate::map_frame::error_chain(&error)
                );
                self.map_load_failed(file_id, &why);
            }
        }
    }

    /// `lamps` switched again on the shown map's new parts; the list's
    /// "map lamps" row follows (on, if the map's would not switch off).
    fn restore_lamps(&mut self, lamps: crate::prop_lamps::KeptLamps) {
        let map_on = lamps.map_on;
        let (Some(content), Some(scene)) = (
            self.content.as_ref(),
            self.renderer
                .as_mut()
                .and_then(eden_render::WindowUi::scene),
        ) else {
            self.list.map_lamps = true;
            return;
        };
        let restored = lamps.restore(
            &mut self.clock.prop_lamps,
            scene,
            (content, &self.clock.props),
        );
        self.list.map_lamps = map_on || restored.is_err();
        if let Err(error) = restored {
            report(&format_args!(
                "map lamps: off refused after the upload: {}",
                crate::map_frame::error_chain(&error)
            ));
        }
    }

    /// One step of swapping a loaded map onto the screen (the render-thread
    /// half of a load); the step after it, or `None` when it was the last.
    ///
    /// **Every piece of the old map goes before the new one arrives.** `Scene`
    /// accumulates parts, so a swap that only loaded would draw both maps'
    /// props at once -- and because both are in world space and maps do not
    /// share an origin, the result is not obviously two maps. It is one map
    /// with debris in it, which reads as a decode fault. The old content goes
    /// with them, so no frame between the steps aims or animates a map whose
    /// parts are not the scene's.
    ///
    /// A step that fails drops the map, old and new
    /// ([`MapView::map_load_failed`]), and closes the screen; not the first
    /// that a lost device fails ([`MapView::upload_failed`]).
    fn install_step(&mut self, install: &mut Install) -> Option<InstallStep> {
        let file_id = install.file_id;
        let uploaded = match (
            install.step,
            install.content.as_ref(),
            self.renderer.as_mut(),
        ) {
            (InstallStep::Environment, Some(content), Some(renderer)) => {
                if let Some(scene) = renderer.scene() {
                    // The hovered prop's parts back on their own
                    // materials while they still exist (its part ids would
                    // name the next map's parts).
                    self.clock.prop_hover.forget(scene);
                    // The declared ground box from the previous map goes with
                    // it, or the next map's prop frustum is fitted to two maps
                    // at once.
                    scene.clear_map();
                    // The switched-off props' parts are gone with their
                    // batches: the next map starts with every prop lit, and
                    // its upload sets its own lamp list.
                    self.clock.prop_lamps = crate::prop_lamps::PropLamps::default();
                    self.list.map_lamps = true;
                }
                self.content = None;
                self.list.upload_settings = super::list::upload_settings();
                super::upload::upload_environment(content, renderer, &mut self.clock)
                    .map(InstallStep::Props)
            }
            (InstallStep::Props(environment), Some(content), Some(renderer)) => {
                super::upload::upload_props(content, renderer, &mut self.clock, environment).map(
                    |parts| {
                        install.parts = Some(parts);
                        InstallStep::Pipelines
                    },
                )
            }
            (InstallStep::Pipelines, Some(content), _) => {
                let later = content.foliage_later;
                self.prepare_content(file_id, later)
                    .map(|()| InstallStep::Show)
            }
            (InstallStep::Show, _, _) => {
                self.show_installed(install);
                Ok(InstallStep::Close)
            }
            (InstallStep::Close, _, _) => return None,
            // No renderer (or the content already shown): nothing to upload.
            _ => Ok(InstallStep::Show),
        };
        match uploaded {
            Ok(next) => Some(next),
            // Neither the new map half on screen nor the old
            // one under it: the map is dropped and the failure said, as a load
            // that produced no map.
            Err(error) => Some(self.upload_failed(install, &error)),
        }
    }

    /// `install`'s step failed with `error`: the step after it. A lost
    /// device's fault is not the map's: it starts over, on the renderer this
    /// frame's draw then builds; a second loss in one install drops it, or a
    /// map that loses the device itself would be tried without end.
    fn upload_failed(
        &mut self,
        install: &mut Install,
        error: &eden_render::RenderError,
    ) -> InstallStep {
        self.note_failure(error);
        if error.is_device_lost() && !install.lost {
            install.lost = true;
            install.start_over();
            return install.step;
        }
        install.content = None;
        install.parts = None;
        let why = format!(
            "its upload failed at {}: {}",
            install.step.name(),
            crate::map_frame::error_chain(error)
        );
        self.map_load_failed(install.file_id, &why);
        InstallStep::Close
    }

    /// The installed map goes on screen, framed and aimed: its agents' first
    /// sync is this frame's.
    fn show_installed(&mut self, install: &mut Install) {
        let file_id = install.file_id;
        if let Some(content) = install.content.take() {
            self.content = Some(content);
            self.bug.map_changed();
        }
        // Its agents' models load off the frame thread from this first sync
        // on, not from the first walk (`agent_view::api::load_off_frame`).
        crate::agent_view::api::load_off_frame(self.content.as_ref());
        if let Some(parts) = install.parts {
            let (patches, tiles) = self.content.as_ref().map_or((0, 0), |content| {
                (content.terrain.patches().len(), content.tiles.len())
            });
            self.list.status = Some(format!(
                "map {file_id}: {patches} patches, {tiles} tile slices, {parts} prop parts"
            ));
            tracing::info!(
                file_id,
                terrain_patches = patches,
                tile_slices = tiles,
                prop_parts = parts,
                "map: swapped"
            );
        }
        // **A new map opens framed rather than inheriting the last camera.**
        // `MapExplorer` gives the reason and it is not cosmetic: two maps
        // differ in size by orders of magnitude, so a distance kept from the
        // previous one opens either inside the ground or too far out to see it.
        self.frame_content();
        self.aim();
    }

    /// Builds the opening orbit for whatever map is loaded.
    fn frame_content(&mut self) {
        let Some(content) = self.content.as_ref() else {
            return;
        };
        let (bounds, spawn) = (content.bounds, content.spawn);
        // A named view (`EDEN_CAMERA`) wins.
        if let Some(orbit) = super::camera::env_orbit() {
            self.orbit = Some(orbit);
            return;
        }
        match crate::replay::opening_orbit(bounds, spawn) {
            Ok(orbit) => self.orbit = Some(orbit),
            Err(error) => {
                self.orbit = None;
                report(&format_args!("no opening camera ({error})"));
            }
        }
    }

    /// Uploads the ground and the props once.
    ///
    /// **The ground does not enter `Scene`.** It is drawn by the terrain pass,
    /// which `WindowUi` records first so its depth rejects everything behind
    /// it; `Scene` holds the props alone, under [`Subject::Props`](eden_render::Subject).
    ///
    /// A map still going on screen starts over: what it uploaded went with
    /// the renderer before this one.
    pub(super) fn load_content(&mut self) -> Result<usize, eden_render::RenderError> {
        // The first map is loaded for its day too: no frame has asked yet.
        self.day_inputs();
        // A new renderer has none of them.
        self.prepare_post();
        if let Some(install) = self.installing.as_mut() {
            install.start_over();
        }
        let (Some(content), Some(renderer)) = (self.content.as_ref(), self.renderer.as_mut())
        else {
            return Ok(0);
        };
        self.list.upload_settings = super::list::upload_settings();
        prewarm(renderer, content.file_id);
        let parts = upload_map(content, renderer, &mut self.clock)?;
        let (file_id, later) = (content.file_id, content.foliage_later);
        self.prepare_content(file_id, later)?;
        Ok(parts)
    }

    /// Has the pipelines the picture goes through after the world built on a
    /// worker while a map loads: its first frame needs them. The options say
    /// whether Day and Night finishes it, for the day itself waits for the
    /// session's map.
    fn prepare_post(&mut self) {
        let finish = self.world_ui(|ui, _, _| ui.finishes_day()).unwrap_or(false);
        if let Some(renderer) = self.renderer.as_ref()
            && let Err(error) = renderer.prepare_post(finish)
        {
            tracing::warn!(%error, "the pipelines after the world were not prepared");
        }
    }

    /// After the upload: every key the map owns, culled or not, is asked for,
    /// and the map shows while workers build them, each part once its own are
    /// there; then the late foliage starts.
    fn prepare_content(
        &mut self,
        file_id: u32,
        foliage_later: bool,
    ) -> Result<(), eden_render::RenderError> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Ok(());
        };
        let (began, before) = (std::time::Instant::now(), renderer.pipeline_stats());
        let queued = renderer.queue_pipelines()?;
        report(&format_args!(
            "map {file_id}: the ground's {} shadow pipelines were ready in {:.1} ms; workers build \
             the rest",
            queued.ground,
            queued.ground_took.as_secs_f64() * 1000.0,
        ));
        crate::load_clock::report_pipelines(
            file_id,
            queued.asked,
            began,
            before,
            renderer.pipeline_stats(),
        );
        // The cache is saved at a frame-report tick, when the workers' builds
        // are in it too.
        if let Some(scene) = renderer.scene() {
            self.parts_wait = (scene.parts_waiting() > 0).then(|| PartsWait::new(file_id));
            crate::pipeline_cache_file::save_key_log(file_id, &scene.pipeline_log());
        }
        if foliage_later {
            self.start_foliage(file_id);
        }
        Ok(())
    }

    /// Loads `file_id`'s foliage on a worker, the map already on screen
    /// (foliage was most of a load); [`Self::poll_foliage`]
    /// uploads it.
    fn start_foliage(&mut self, file_id: u32) {
        if let Some(old) = self.foliage_load.take() {
            old.cancel();
        }
        let loaders = std::sync::Arc::clone(&self.loaders);
        let runtime = self.runtime.clone();
        let spawned = map_load::Background::spawn(file_id, move |progress| {
            let _entered = runtime.as_ref().map(tokio::runtime::Handle::enter);
            let foliage =
                crate::map_load::parts::load_map_foliage(file_id, &loaders.foliage_chain, progress);
            (!progress.is_cancelled()).then_some(foliage)
        });
        match spawned {
            Ok(load) => self.foliage_load = Some(load),
            Err(error) => report(&format_args!(
                "map {file_id}: no foliage thread could start: {error}"
            )),
        }
    }

    /// Takes the late foliage when it arrived for the map on screen: uploads
    /// it (fading in) and builds its pipelines.
    fn poll_foliage(&mut self) {
        // Its map is not `content` until the install shows it.
        if self.installing.is_some() {
            return;
        }
        let Some(load) = self.foliage_load.as_ref() else {
            return;
        };
        let foliage = match load.poll() {
            map_load::Poll::Pending => return,
            map_load::Poll::Ready(foliage) => foliage,
            map_load::Poll::Lost => None,
        };
        let id = load.id;
        self.foliage_load = None;
        let (Some(foliage), Some(content), Some(renderer)) =
            (foliage, self.content.as_mut(), self.renderer.as_mut())
        else {
            return;
        };
        if content.file_id != id {
            return;
        }
        let mod2x = content.lighting.mod2x;
        let uploaded = super::upload::upload_foliage(
            &foliage,
            renderer,
            &mut self.clock,
            (
                mod2x,
                &content.vis,
                content
                    .lightmap
                    .as_deref()
                    .map(|plate| (plate, content.env.lightmap_placement)),
            ),
        )
        .and_then(|_| renderer.queue_pipelines());
        match uploaded {
            Ok(_) => {
                content.foliage = std::sync::Arc::new(foliage);
                // Uploading this map again uploads it too: not loaded twice.
                content.foliage_later = false;
                if let Some(scene) = renderer.scene() {
                    scene.set_fade_in_opacity(0.0);
                    // The foliage's keys join the log.
                    crate::pipeline_cache_file::save_key_log(id, &scene.pipeline_log());
                }
                self.foliage_fade = Some(std::time::Instant::now());
            }
            Err(error) => self.note_failure(&error),
        }
    }

    /// Says in the log when the last part has the passes it waited for.
    fn poll_waiting_parts(&mut self) {
        let (Some(wait), Some(renderer)) = (self.parts_wait.as_mut(), self.renderer.as_mut())
        else {
            return;
        };
        let record = renderer.last_phases().record;
        let Some(scene) = renderer.scene() else {
            return;
        };
        wait.frame(scene.parts_came_in(), record);
        if scene.parts_waiting() == 0 && !wait.came_in {
            crate::report(&format_args!("{}", wait.line()));
            self.parts_wait = None;
        }
    }

    /// The late foliage's fade-in, one frame's step.
    fn advance_foliage_fade(&mut self) {
        let (Some(began), Some(renderer)) = (self.foliage_fade, self.renderer.as_mut()) else {
            return;
        };
        let opacity = (began.elapsed().as_secs_f32() / FOLIAGE_FADE_IN).min(1.0);
        if let Some(scene) = renderer.scene() {
            scene.set_fade_in_opacity(opacity);
        }
        if opacity >= 1.0 {
            self.foliage_fade = None;
        }
    }
}

/// Has the pipelines map `file_id` asked for last time (its key log, the OIT
/// pair's asks with it) built on a worker while the map loads, and starts its
/// new log: the last map's keys are not its own. Nothing before the renderer
/// has a scene; [`MapView::load_content`] comes with one.
fn prewarm(renderer: &mut eden_render::WindowUi, file_id: u32) {
    let Some(scene) = renderer.scene() else {
        return;
    };
    scene.clear_pipeline_log();
    if let Some(log) = crate::pipeline_cache_file::read_key_log(file_id) {
        let keys = renderer.prewarm_pipelines(&log);
        report(&format_args!(
            "map {file_id}: pre-warming {keys} pipeline keys"
        ));
    }
}

/// Whose agents a load draws: the session's world for the session's own map
/// change (`StoC 421`, `MapAgentsFrom::session`), the viewer's for a list
/// click or a replay leg (that map is not the session's).
fn agents_from(session_load: bool, world: Option<&SessionWorld>, synthetic: bool) -> MapAgentsFrom {
    match world.filter(|_| session_load) {
        Some(world) => {
            MapAgentsFrom::session(world.clone(), synthetic, crate::ui_flow::mock_requested())
        }
        None => MapAgentsFrom::viewer(),
    }
}

/// An arrived map going on screen, one [`InstallStep`] per frame behind the
/// loading screen, as the client loads behind its own: the one-frame install
/// carried the upload, the pipelines and the agents' first sync together
/// (264 ms).
pub(super) struct Install {
    file_id: u32,
    /// Until [`InstallStep::Show`] puts it on screen.
    content: Option<MapContent>,
    step: InstallStep,
    /// The prop parts uploaded; `None` until then, and after a failed step.
    parts: Option<usize>,
    /// A step met a lost device ([`MapView::upload_failed`]).
    lost: bool,
}

impl Install {
    fn new(content: MapContent) -> Self {
        Self {
            file_id: content.file_id,
            content: Some(content),
            step: InstallStep::Environment,
            parts: None,
            lost: false,
        }
    }

    /// Back to the first step, unless the map is on screen already or failed.
    fn start_over(&mut self) {
        if self.content.is_some() {
            self.step = InstallStep::Environment;
            self.parts = None;
        }
    }
}

/// The steps of an [`Install`], one per frame, in order.
#[derive(Clone, Copy, Debug)]
enum InstallStep {
    /// The old map's props, bounds and content go; the ground, sky and water
    /// upload (`upload::upload_environment`).
    Environment,
    /// The props and foliage upload (`upload::upload_props`).
    Props(super::upload::EnvironmentUploaded),
    /// Every pipeline the map owns is built; the late foliage starts.
    Pipelines,
    /// The map becomes the content, framed and aimed (its agents' first sync).
    Show,
    /// The loading screen closes over the shown map.
    Close,
}

impl InstallStep {
    /// The step's name, for its log line.
    const fn name(self) -> &'static str {
        match self {
            Self::Environment => "ground, sky, water",
            Self::Props(_) => "props",
            Self::Pipelines => "pipelines",
            Self::Show => "show",
            Self::Close => "close",
        }
    }
}

/// How often the map window redraws while a load runs, to move the bar.
pub(super) const LOAD_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// Seconds the late foliage takes to fade in (the client loads it with the
/// map).
const FOLIAGE_FADE_IN: f32 = 0.5;

/// What the game layer's loading screen does this frame for a list load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ScreenStep {
    /// A load started (or replaced another): a new screen at this fraction.
    Begin(f32),
    /// The same load moved on.
    Progress(f32),
    /// The load is over: the screen fades out.
    Close,
    /// Nothing loads and no screen is up.
    Idle,
}

/// Whether the shown map uploads again ([`MapView::reupload_if_stale`]):
/// "Texture Quality" / "Terrain Quality" / "Sky" are `now`, not those it was
/// `uploaded` with, a map is `shown`, and no map is `installing` (an install
/// reads them itself, and is checked again when it ends).
pub(super) fn reupload_wanted(
    now: (u32, u32, bool),
    uploaded: (u32, u32, bool),
    shown: bool,
    installing: bool,
) -> bool {
    now != uploaded && shown && !installing
}

/// `shown`: the map a screen is up for; `now`: the load running, its map and
/// fraction.
pub(super) fn screen_step(shown: Option<u32>, now: Option<(u32, f32)>) -> ScreenStep {
    match (shown, now) {
        (Some(up), Some((id, fraction))) if up == id => ScreenStep::Progress(fraction),
        (_, Some((_, fraction))) => ScreenStep::Begin(fraction),
        (Some(_), None) => ScreenStep::Close,
        (None, None) => ScreenStep::Idle,
    }
}

impl MapView {
    /// A list load on the session's game layer: the client's loading screen
    /// (`crate::world_ui`), not an egui bar. Without a layer, nothing here;
    /// the bare viewer has [`show_load_progress`]'s line.
    pub(super) fn feed_loading_screen(&mut self) {
        let now = self
            .loading
            .as_ref()
            .map(|load| (load.id, load.progress.snapshot().fraction()));
        let step = screen_step(self.loading_screen, now);
        let spec = self.loading_spec;
        let fed = self.world_ui(|ui, tree, res| match step {
            ScreenStep::Begin(fraction) => match spec {
                Some(spec) => ui.begin_loading_spec(tree, res, &spec, fraction),
                None => ui.begin_loading(tree, res, fraction),
            },
            ScreenStep::Progress(fraction) => ui.loading_progress(fraction),
            ScreenStep::Close => ui.close_loading(),
            ScreenStep::Idle => {}
        });
        if fed.is_some() {
            self.loading_screen = now.map(|(id, _)| id);
        }
    }
}

/// The bare viewer's load line (no game layer, so no loading screen): a small
/// floating panel at the top of the map, so it shows whether or not the map
/// list is open. Text only; the bar is the game layer's.
pub(super) fn show_load_progress(
    ui: &egui::Ui,
    file_id: u32,
    snapshot: eden_client::load_progress::Snapshot,
) {
    egui::Area::new(egui::Id::unique("map-load-progress"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 12.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(LOAD_PANEL_WIDTH);
                ui.label(format!("Loading map {file_id}: {}", snapshot.label()));
            });
        });
}

/// Width of the load panel, in points.
const LOAD_PANEL_WIDTH: f32 = 320.0;

/// A shown map's parts that wait for their pipelines, for the log.
#[derive(Debug)]
pub(super) struct PartsWait {
    file_id: u32,
    began: std::time::Instant,
    parts: usize,
    /// The longest record of a frame that parts came in with, or of the one
    /// after it: the lists of what casts are built again in either.
    longest: std::time::Duration,
    /// Parts came in with the last frame.
    came_in: bool,
}

impl PartsWait {
    fn new(file_id: u32) -> Self {
        Self {
            file_id,
            began: std::time::Instant::now(),
            parts: 0,
            longest: std::time::Duration::ZERO,
            came_in: false,
        }
    }

    /// The last frame drew `parts` that had waited, and took `record`.
    fn frame(&mut self, parts: usize, record: std::time::Duration) {
        if parts > 0 || self.came_in {
            self.longest = self.longest.max(record);
        }
        self.parts = self.parts.saturating_add(parts);
        self.came_in = parts > 0;
    }

    fn line(&self) -> String {
        format!(
            "map {}: {} parts came in after its load, the last after {} ms; the longest frame of \
             them took {:.1} ms to record",
            self.file_id,
            self.parts,
            self.began.elapsed().as_millis(),
            self.longest.as_secs_f64() * 1000.0,
        )
    }
}

#[cfg(test)]
mod tests;
