//! `MapView::frame`'s phases, kept apart so no one function grows giant;
//! `frame` calls them in order.
//!
//! Eden-original wiring; see `super`'s module docs.

use eden_ui::game::work;

use super::{MAX_WORLD_ORDERS, MapView, report};

impl MapView {
    /// The world UI's settings into the view: the Options window's rebinds,
    /// the camera, mouse-walk and double-tap prefs, and the Shadow quality.
    pub(super) fn world_ui_prefs_frame(&mut self) {
        // The Options window's rebinds and camera prefs (`crate::options`).
        if let Some(binds) = self.world_ui(|ui, _, _| ui.take_binds()).flatten() {
            self.binds = binds;
        }
        if let Some((camera, changed)) = self.world_ui(|ui, _, _| ui.camera_prefs()) {
            if changed {
                self.dev.smoothing = camera.smoothing;
            }
            self.fov_y = crate::options::camera_fov_y(camera.fov_degrees);
            crate::agent_view::input::apply_camera_prefs(self.content.as_ref(), camera);
        }
        // The drop lists, only when the session holds another revision.
        if let Some(sent) = crate::agent_view::api::drop_lists_revision(self.content.as_ref())
            && let Some((revision, lists)) = self.world_ui(|ui, _, _| ui.drop_lists(sent)).flatten()
        {
            crate::agent_view::api::apply_drop_lists(self.content.as_ref(), revision, lists);
        }
        // The Drops page's "Spawn all blocked items (n)".
        if let Some(blocked) = crate::agent_view::api::blocked_drops(self.content.as_ref())
            && self.world_ui(|ui, tree, _| ui.blocked_drops(tree, blocked)) == Some(true)
        {
            crate::agent_view::api::spawn_blocked_drops(self.content.as_ref());
        }
        if let Some(walking) = self.world_ui(|ui, _, _| ui.mouse_walking()) {
            crate::agent_view::input::apply_mouse_prefs(self.content.as_ref(), walking);
        }
        if let Some(double_tap) = self.world_ui(|ui, _, _| ui.walk_double_tap()) {
            crate::agent_view::input::apply_walk_prefs(self.content.as_ref(), double_tap);
        }
        // The Shadow quality the character shadows honour.
        if let Some(quality) = self.world_ui(|ui, _, _| ui.shadow_quality()) {
            crate::agent_view::apply_shadow_quality(self.content.as_ref(), quality);
        }
    }

    /// A compass flag, a carried skill or a kit's tool drag: the next world
    /// click is its drop; the compass's placed flags go to the world.
    pub(super) fn world_drop_frame(&mut self) {
        // A compass flag being placed, a carried skill, or a kit's tool drag
        // takes the next world click as its drop.
        let flagging = self.maps_hud.flag_dropping();
        let carrying = self
            .world_ui(|ui, _, _| ui.carrying_skill() || ui.tool_active())
            .unwrap_or(false);
        crate::agent_view::api::set_world_drop(self.content.as_ref(), flagging || carrying);
        if let Some(point) = crate::agent_view::api::take_world_drop(self.content.as_ref()) {
            if flagging {
                self.maps_hud.drop_on_world(point);
            } else {
                self.world_ui(|ui, tree, _| ui.drop_on_world(tree));
            }
        }
        // The compass's placed flags stand in the world too.
        crate::agent_view::api::set_world_flags(
            self.content.as_ref(),
            &self.maps_hud.world_flags(),
        );
    }

    /// The observer's camera agent and marker into the agent view.
    pub(super) fn observer_frame(&mut self) {
        // The observer's camera agent (`172`, the observer control).
        let follow = self.world_ui(|ui, _, _| ui.observer_follow()).flatten();
        let observing = self.world_ui(|ui, _, _| ui.observer()).unwrap_or(false);
        crate::agent_view::input::set_observer_follow(self.content.as_ref(), follow, observing);
        // The observer box's Auto tick: the auto camera.
        let auto = self
            .world_ui(|ui, _, _| ui.observer_auto_camera())
            .unwrap_or(false);
        crate::agent_view::input::set_observer_auto(self.content.as_ref(), auto);
        // Or `173`'s marker, at its `141` position.
        let marker = self.world_ui(|ui, _, _| ui.observer_marker()).flatten();
        let id = marker.map(|(id, _)| id);
        let marker = marker.and_then(|(id, count)| Some((self.maps_hud.marker_point(id)?, count)));
        crate::agent_view::input::set_observer_marker(self.content.as_ref(), id, marker);
        // The viewer's own choice, which ends the free camera.
        let free = crate::agent_view::input::observer_free(self.content.as_ref());
        let chosen = self
            .world_ui(|ui, _, _| ui.observer_choice(free))
            .flatten()
            .or(self
                .maps_hud
                .take_marker_choice()
                .map(crate::agent_view::input::ObserverPick::Marker));
        if let Some(pick) = chosen {
            crate::agent_view::input::observer_pick(self.content.as_ref(), pick);
        }
    }

    /// The agent view's orders, kept for the shell to send.
    pub(super) fn world_orders_frame(&mut self) {
        // The agent view's orders (`193`), for the shell to send.
        self.world_orders
            .extend(crate::agent_view::api::take_orders(self.content.as_ref()));
        // Nobody takes them without a session: keep the newest only.
        let excess = self.world_orders.len().saturating_sub(MAX_WORLD_ORDERS);
        self.world_orders.drain(..excess);
    }

    /// The world UI's dolls: the Inventory doll's subject and links, the
    /// Armory, the controlled character's sex, the Skills window's posse.
    pub(super) fn dolls_frame(&mut self) {
        // The Inventory doll's subject: the controlled agent while the
        // dialog is open (`WorldUi::doll_request`). The agent id is the
        // session's, so its world answers first: with `EDEN_AGENTS` the view
        // draws a synthetic set whose agent 11 is an NPC.
        // The player's prebuilt flag is the player's own `89`
        // row's bit `0x800`, read each frame once the row came.
        if let Some(prebuilt) = self
            .session_world
            .as_ref()
            .and_then(crate::ui_flow::session_world::SessionWorld::controlled_prebuilt)
        {
            self.set_prebuilt(prebuilt);
        }
        let doll_agent = self
            .world_ui(|ui, tree, _| ui.doll_request(tree))
            .flatten()
            .and_then(|request| request.agent);
        // The weapons in its hands.
        let links = doll_agent
            .and_then(|agent| {
                self.session_world
                    .as_ref()
                    .map(|world| world.figure_links(agent))
            })
            .unwrap_or_default();
        self.world_ui(|ui, _, _| ui.set_doll_links(links));
        let doll = doll_agent.and_then(|agent| {
            self.session_world
                .as_ref()
                .and_then(|world| world.agent_key(agent))
                .or_else(|| {
                    crate::agent_view::api::agent_kind(self.content.as_ref(), agent).map(Into::into)
                })
        });
        self.world_ui(|ui, _, _| ui.set_doll_subject(doll));
        self.armory_frame();
        // A composite item's icon is the controlled character's sex's
        // geometry (the composite's UI texture load).
        if let Some(sex) = self
            .session_world
            .as_ref()
            .and_then(crate::ui_flow::session_world::SessionWorld::controlled_sex)
        {
            self.world_ui(|ui, _, res| ui.set_controlled_sex(res, sex));
        }
        // The Skills window's posse dolls: each shown agent's kind, the
        // session's world first (the mock heroes stand there), as the doll's.
        let posse = self
            .world_ui(|ui, _, _| ui.posse_doll_request())
            .unwrap_or_default();
        let subjects = posse
            .into_iter()
            .map(|(id, agent)| {
                let kind = self
                    .session_world
                    .as_ref()
                    .and_then(|world| world.agent_kind(agent))
                    .or_else(|| crate::agent_view::api::agent_kind(self.content.as_ref(), agent));
                (id, kind)
            })
            .collect();
        self.world_ui(|ui, _, _| ui.set_posse_subjects(subjects));
    }

    /// The frame's sound: the game layer's UI sounds and the world's, the
    /// cinematic's audio, post and env fades, thunder, weather, captions, lip
    /// sync and the voices.
    #[expect(clippy::too_many_lines, reason = "one step per sound source, in order")]
    pub(super) fn sound_frame(&mut self, gw: &mut Option<eden_ui::game::GameFrame>, focused: bool) {
        // Sound (`crate::audio`): the game layer's UI sounds, the listener at
        // the camera, then the audio update.
        let camera = self.orbit.as_ref().map(|o| (o.eye(), o.focus()));
        let map = self.content.as_ref().map(|content| content.file_id);
        let cues = self
            .session_world
            .as_ref()
            .map_or_default(crate::ui_flow::session_world::SessionWorld::take_music_cues);
        let mut steps = crate::agent_view::effects::take_step_sounds(self.content.as_ref());
        // The map props' placed sounds
        // (the animation's new sounds, played with flags `0x801`) and their ambient
        // loops (flags `0x811`, once per prop).
        steps.extend(self.clock.props.take_sounds().into_iter().map(|sound| {
            (
                sound.file,
                sound.flags,
                sound.position,
                sound.param,
                std::borrow::Cow::Borrowed(&[][..]),
                Some(crate::agent_view::effects::SoundFollow::Prop(
                    sound.prop_index,
                )),
            )
        }));
        // The reward screen's model's, at its place: the world's origin.
        steps.extend(
            self.world_ui(|ui, _, _| ui.take_reward_sounds())
                .unwrap_or_default()
                .into_iter()
                .map(|sound| {
                    (
                        sound.file,
                        sound.flags,
                        sound.position,
                        sound.param,
                        std::borrow::Cow::Borrowed(&[][..]),
                        None,
                    )
                }),
        );
        // The props switched off: their running loops stop before this
        // frame's plays (one switched on again starts anew).
        let prop_stops = self.clock.props.take_sound_stops();
        // The player-died / player-resurrected sound plays
        // on the controlled player's dead bit (`eden_client::death_sound`).
        let dead = self
            .session_world
            .as_ref()
            .map(crate::ui_flow::session_world::SessionWorld::player_dead);
        let observing = self.world_ui(|ui, _, _| ui.observer()).unwrap_or(false);
        let was = std::mem::replace(&mut self.player_dead_seen, dead);
        let mut effects: Vec<(u32, u32)> = dead
            .and_then(|now| eden_client::death_sound::on_status(was, now, observing))
            .map(|file| (file, eden_client::death_sound::FLAGS))
            .into_iter()
            .collect();
        // The player's own pickups (the item's pickup trigger).
        effects.extend(
            self.world_ui(|ui, _, _| ui.take_pickup_sounds())
                .unwrap_or_default()
                .into_iter()
                .map(|file| (file, eden_client::pickup_sound::FLAGS)),
        );
        // The cinematic's `PostProcOverride*` calls, to
        // the override before this frame's post-process advance.
        for call in self
            .world_ui(|ui, _, _| ui.take_cinematic_post())
            .unwrap_or_default()
        {
            self.clock.death.call(call);
        }
        // A drink's (`107`), the same way.
        for call in self
            .world_ui(|ui, _, _| ui.take_drink_post())
            .unwrap_or_default()
        {
            self.clock.death.call(call);
        }
        work::part("what sounds");
        // The pad's sticks to the walk and the camera.
        let sticks = self
            .world_ui(|ui, _, _| ui.gamepad_sticks())
            .unwrap_or_default();
        crate::agent_view::input::apply_pad_sticks(self.content.as_ref(), sticks);
        // The cinematic's `EnvFade` calls: the map's
        // environment decoded again with them and uploaded.
        let fades = self
            .world_ui(|ui, _, _| ui.take_cinematic_env_fades())
            .unwrap_or_default();
        if !fades.is_empty() {
            self.apply_env_fades(&fades);
        }
        work::part("environment fades");
        // The cinematic's sounds (the script's sound plays).
        let cine = self
            .world_ui(|ui, _, _| ui.take_cinematic_audio())
            .unwrap_or_default();
        // The claps that arrived this tick.
        let claps = self.clock.weather.take_claps();
        // The condition's own sounds due this tick.
        let weather_sounds = self.clock.weather.take_sounds();
        let weather_silence = self.clock.weather.take_silence();
        let audio = self
            .audio
            .get_or_insert_with(crate::audio::Audio::open_shared);
        let mut audio = audio.borrow_mut();
        work::part("opening the sound");
        let instance = self.maps_hud.instance();
        audio.stop_props(&prop_stops);
        // The map's sight test for the voices' occlusion.
        crate::agent_view::effects::with_audio_sight(self.content.as_ref(), |sight| {
            audio.world_frame(
                gw.as_mut(),
                focused,
                (map, instance),
                camera,
                &cues,
                &steps,
                &effects,
                sight,
            );
        });
        audio.cinematic(&cine);
        if weather_silence {
            audio.stop_weather();
        }
        audio.thunder(&claps);
        audio.weather_sounds(&weather_sounds, camera);
        work::part("sounds started");
        // The voice's `caption` triggers to the cinematic.
        let captions = audio.take_caption_triggers();
        // The agents' movable sounds follow them.
        let content = self.content.as_ref();
        audio.follow_agents(|follow| crate::agent_view::effects::sound_root(content, follow));
        // The speakers' lip sync, to the agents' models.
        let lip_sync = audio.take_lip_sync();
        drop(audio);
        if captions > 0 {
            self.world_ui(|ui, _, _| ui.cinematic_caption_triggers(captions));
        }
        if !lip_sync.is_empty() {
            self.world_ui(|ui, _, _| ui.cinematic_lip_sync(lip_sync));
        }
        // The lines to the TTS provider, focus-gated; its MP3 on
        // the dialog bus (GWToolbox has no other voice).
        let session_world = self.session_world.clone();
        let audio = self.audio.clone();
        let (voice_on, lines) = self
            .world_ui(|ui, _, _| {
                ui.take_voice_lines(
                    focused,
                    |agent| session_world.as_ref().and_then(|w| w.agent_kind(agent)),
                    |agent| session_world.as_ref().and_then(|w| w.voice_npc(agent)),
                    |file| audio.as_ref().and_then(|a| a.borrow().dat_file(file)),
                )
            })
            .unwrap_or_default();
        // No world UI: no lines either (above), and no driver (offline).
        let voices = self
            .world_ui(|ui, _, _| ui.web_feeds().tts_frame(voice_on, lines))
            .unwrap_or_default();
        // A bubble's voice plays where its speaker was last drawn.
        let placed: Vec<(u32, [f32; 3])> = self
            .world_ui(|ui, _, _| {
                voices
                    .iter()
                    .filter_map(|v| match v {
                        crate::web_feeds::host::Voice::Mp3 {
                            agent,
                            positional: true,
                            ..
                        } => ui.speech_position(*agent).map(|p| (*agent, p)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut log: Vec<String> = voices
            .iter()
            .filter_map(|v| match v {
                crate::web_feeds::host::Voice::Log(line) => Some(line.clone()),
                _ => None,
            })
            .collect();
        if let Some(audio) = self.audio.as_ref() {
            log.extend(audio.borrow_mut().tts(&voices, |agent| {
                placed.iter().find(|p| p.0 == agent).map(|p| p.1)
            }));
        }
        // "Recent Activity".
        if !log.is_empty() {
            self.world_ui(|ui, _, _| {
                for line in log {
                    ui.voice_log(line);
                }
            });
        }
    }

    /// A lost device rebuilt; a failed frame's world pipelines rebuilt once
    /// per failure (`true`: the next frame is asked at once).
    pub(super) fn recover_failed_frame(
        &mut self,
        drawn: &Result<eden_render::Frame, eden_render::RenderError>,
        presented: bool,
    ) -> bool {
        if matches!(&drawn, Err(error) if error.is_device_lost()) {
            self.rebuild_lost_device();
        }
        // A failed frame (not a lost device) rebuilds
        // the world's pipelines once per failure, so one left from another
        // render pass (an MSAA change) cannot fail every frame after; the
        // next frame is asked at once.
        let recover = matches!(&drawn, Err(error) if !error.is_device_lost())
            && self.failed.is_some()
            && self.recovered != self.failed;
        if recover {
            self.recovered.clone_from(&self.failed);
            if let Some(renderer) = self.renderer.as_mut()
                && let Err(error) = renderer.rebuild_world()
            {
                report(&format_args!(
                    "the world rebuild after a failed frame failed: {}",
                    crate::map_frame::error_chain(&error)
                ));
            }
        } else if presented {
            self.recovered = None;
        }
        recover
    }
}
