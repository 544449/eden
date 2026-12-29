//! The world's step: the frame advance, the dev settings applied, the frame's dt, the simulation, the step, sibling bounds, the viewpoint fade.

use eden_client::agent_model::synthetic::demo_scene;

use super::input::CameraInput;
use super::offline_set::{
    DEBUG_CAST_PARTICLE_FRAMES, own_player_state, synthetic_deformer, synthetic_gadget_colours,
    synthetic_gadgets, tabard_key,
};
use super::{
    AgentId, AgentPaint, ClickView, DevSettings, DrawnFacings, GHOST_ID_BASE, Inner, Instant,
    LINK_ID_BASE, Live, MapPick, MapPoint, ScenePool, SyntheticAgents, drawn_gadgets, drawn_links,
    frames_from, ghost_agent_id, item_paints, link_of, planes_of, table_of, timing_reports,
};

/// The wall time from `last` to `now`, seconds: one frame's whole step,
/// never negative (a clock that steps back gives 0). The client does not
/// cap its per-frame advance step and caps only its drawn frame's step at
/// one second; Eden has one step for the walk, the agents and the camera
/// and leaves it uncapped.
fn wall_dt(last: Instant, now: Instant) -> f32 {
    now.saturating_duration_since(last).as_secs_f32()
}

impl Live {
    /// The window's frame in the client's order: the walk keys (seeded from
    /// last frame's camera), the agents ([`Live::simulate`]), then the camera
    /// on this frame's drawn player — so the picture is never a frame behind.
    /// The camera's eye and look-at point, when it runs.
    pub fn advance_frame(
        &mut self,
        dt: f32,
        input: CameraInput,
        pick: Option<&MapPick>,
        terrain_height: &dyn Fn(MapPoint) -> Option<f32>,
    ) -> Option<([f32; 3], [f32; 3])> {
        let began = Instant::now();
        self.feed_walk();
        // Frozen, the world's step is 0 s; the camera keeps the frame's.
        let world_dt = if self.frozen { 0.0 } else { dt };
        self.session_walk(world_dt);
        self.simulate(world_dt, pick, terrain_height);
        let follow = self.follow_frame(dt, input, pick);
        self.stage_times.advance = self.stage_times.advance.saturating_add(began.elapsed());
        follow
    }

    /// The dev settings this frame: the camera smoothing and the freeze.
    pub(super) fn apply_dev(&mut self, dev: DevSettings) {
        if let Some(camera) = self.camera.as_mut() {
            camera.set_smoothing(dev.smoothing);
        }
        // A real world must not stop.
        self.frozen = dev.freeze && self.session.is_none();
        self.dev = dev;
    }

    /// This frame's seconds on the agents' clock: the held shot clock
    /// (`EDEN_ANIM_T`: the script from its start to the held time), else the
    /// wall time since the last frame; through the Effect viewer's clock
    /// while it plays (`viewer_play::transport`).
    pub(super) fn frame_dt(&mut self) -> f32 {
        let now = Instant::now();
        let dt = match self.hold.take() {
            Some(held) => {
                let at = self
                    .synthetic
                    .as_ref()
                    .map_or(0.0, SyntheticAgents::seconds);
                (held - at).max(0.0)
            }
            None => self.last.map_or(0.0, |last| wall_dt(last, now)),
        };
        self.last = Some(now);
        self.viewer.frame_dt(dt)
    }

    /// The world's frame (the advance: the walk, then the agent view's advance): the
    /// set steps by `dt`, its snapshot becomes this frame's drawn frames,
    /// standing on their path plane (the pick, else `terrain_height`), and
    /// the view eases their facings. Kept for [`Live::step`] and the camera.
    #[allow(clippy::too_many_lines, reason = "one agent frame, step by step")]
    pub fn simulate(
        &mut self,
        dt: f32,
        pick: Option<&MapPick>,
        terrain_height: &dyn Fn(MapPoint) -> Option<f32>,
    ) {
        let mut frames = Vec::new();
        let mut left_match = false;
        if let Some(synthetic) = self.synthetic.as_mut() {
            // The world in the script's own event times (a long hold is exact).
            synthetic.step(dt);
            // Agents stand on their path plane: the terrain, or the prop
            // (bridge, stairs) it is bound to, asked with each drawn model's
            // radius (`eden_client::agent_ground`). Without
            // the pick, the terrain alone.
            let snapshot = if let Some(pick) = pick {
                let ground = eden_client::agent_ground::AgentGround::new(pick);
                let snapshot = synthetic.snapshot(&ground);
                frames = frames_from(&snapshot, synthetic.kinds()).0;
                ground.stand_frames(&snapshot, &mut frames, |frame| {
                    let (_, model) = self.world.placement(frame.agent_id)?;
                    Some(self.world.model(model)?.pick_cylinder().radius)
                });
                snapshot
            } else {
                let snapshot = synthetic.snapshot(&terrain_height);
                frames = frames_from(&snapshot, synthetic.kinds()).0;
                snapshot
            };
            // The view eases each drawn facing toward the world's;
            // the world itself turned at once.
            let world = &self.world;
            let status = |id: u32| world.status_word(id);
            self.facings
                .ease_with(&snapshot, &mut frames, (dt, &status));
            self.planes = planes_of(&snapshot);
            // The offline set draws every agent it has: no table beyond them.
            self.table.clear();
            for frame in &mut frames {
                frame.placement.scale = demo_scene::scale(&frame.kind);
            }
            // "Demo NPCs" off: left out of the drawn set, so its sync
            // despawns them (and spawns them again once back).
            if !self.dev.demo_npcs {
                frames.retain(|frame| !synthetic.is_demo(AgentId(frame.agent_id)));
            }
            self.links = drawn_links(&frames, synthetic.kinds(), &status, &self.weapons_hidden);
            self.gadgets = synthetic_gadgets(&frames);
            self.paints = synthetic_gadget_colours(&self.gadgets, &mut self.paint_tabards);
            self.paints.extend(item_paints(&frames, &self.links));
            synthetic_deformer(&mut self.world, &frames);
        } else if let Some(session) = self.session.as_ref() {
            // The per-frame agent advance on this frame's time (after the walk): the
            // drawn copies move once per drawn frame, never on the worker's cadence
            // (`SessionWorld::viewer_frame`).
            session.viewer_frame(dt, self.session_player.navmesh(session));
            // The session's world, on the viewer's ground: its agents stand on
            // their path planes and ease and turn like the synthetic set's.
            let frame = if let Some(pick) = pick {
                let ground = eden_client::agent_ground::AgentGround::new(pick);
                session.snapshot(&ground).map(|frame| {
                    let mut drawn = frames_from(&frame.snapshot, &frame.kinds).0;
                    ground.stand_frames(&frame.snapshot, &mut drawn, |f| {
                        let (_, model) = self.world.placement(f.agent_id)?;
                        Some(self.world.model(model)?.pick_cylinder().radius)
                    });
                    (frame, drawn)
                })
            } else {
                session.snapshot(&terrain_height).map(|frame| {
                    let drawn = frames_from(&frame.snapshot, &frame.kinds).0;
                    (frame, drawn)
                })
            };
            if let Some((frame, mut drawn)) = frame {
                self.names = std::sync::Arc::clone(&frame.names);
                self.plates.clone_from(&frame.plates);
                self.item_types.clear();
                self.item_types.extend(frame.item_types.iter().copied());
                self.loot.clone_from(&frame.loot);
                // A removed agent's status word goes with it.
                let known: eden_core::ids::IdSet =
                    frame.snapshot.agents.iter().map(|r| r.id.0).collect();
                self.world.retain_statuses(|id| known.contains(&id));
                if frame.instance != self.session_instance {
                    self.session_instance = frame.instance;
                    left_match = self.observing;
                    self.facings = DrawnFacings::default();
                    self.session_player.restart();
                    // The instance's agents are new.
                    self.weapons_hidden.clear();
                    self.fades.clear();
                    // Nobody wades in the new instance yet.
                    self.wading.clear();
                    for (_, id) in std::mem::take(&mut self.wade_ghosts) {
                        self.ghosts.destroy(id);
                    }
                    self.wade_pending.clear();
                }
                self.session_player.agent = frame.controlled;
                let state = own_player_state(&frame, &drawn);
                self.session_player
                    .note(frame.instance, frame.reported, state);
                let world = &self.world;
                let status = |id: u32| world.status_word(id);
                self.facings
                    .ease_with(&frame.snapshot, &mut drawn, (dt, &status));
                self.planes = planes_of(&frame.snapshot);
                self.table = table_of(&frame.snapshot, &frame.kinds);
                self.links = drawn_links(&drawn, &frame.kinds, &status, &self.weapons_hidden);
                self.gadgets = drawn_gadgets(&frame.snapshot, &frame.kinds);
                // Their `274` / `276` colours, the items' dyes.
                let mut tabards = Vec::new();
                self.paints = self
                    .gadgets
                    .iter()
                    .filter_map(|&(id, _)| {
                        // A guild team's `276` paints its emblem.
                        if let Some((team, colour)) = frame.kinds.gadget_team(id)
                            && let Some(tabard) = frame.kinds.team_tabard(team)
                        {
                            let key = tabard_key(colour, tabard);
                            tabards.push((key, tabard));
                            return Some((id, AgentPaint::Tabard { colour, key }));
                        }
                        Some((id, AgentPaint::Colour(frame.kinds.gadget_colour(id)?)))
                    })
                    .collect();
                self.paint_tabards.extend(tabards);
                self.paints.extend(item_paints(&drawn, &self.links));
                self.pickups.clone_from(frame.kinds.pickups());
                self.weapon_sounds = drawn
                    .iter()
                    .map(|f| (f.agent_id, frame.kinds.weapon_sound(f.agent_id)))
                    .collect();
                frames = drawn;
            }
        }
        if left_match {
            self.leave_free_camera();
        }
        self.unarm_and_fade(&mut frames, dt);
        self.note_shadow_livings(&frames);
        self.prepared = Some((frames, dt));
    }

    /// Advances by `dt`, applies the clicks, syncs the drawn set with the
    /// world, poses it.
    #[allow(clippy::too_many_lines, reason = "one frame's stages, in order")]
    pub(super) fn step(
        &mut self,
        inner: &Inner,
        scene: &mut eden_render::Scene,
        view: &ClickView,
        (mod2x, vis): (
            bool,
            Option<(
                &eden_client::map_content::vis::MapVis,
                &eden_client::map_content::vis::WorkingCells,
            )>,
        ),
    ) -> Result<(), eden_render::RenderError> {
        // This frame's simulated frames (`Inner::animate` made sure of them).
        let (mut frames, dt) = self.prepared.take().unwrap_or_default();
        self.targets = std::cell::OnceCell::new();
        let began = Instant::now();
        // What the model worker finished, then the effects that waited for
        // it (their ghosts spawn in this frame's sync).
        self.retry_waiting_effects(inner);
        // `174`'s redraws, before any sync (`view_qol`);
        // the offline one (`avatar_demo`).
        self.avatar_demo_frame();
        self.feed_class_overrides();
        let delayed = self.click_delay > 0;
        self.click_delay = self.click_delay.saturating_sub(1);
        let clicked = !self.clicks.is_empty() && !delayed;
        let sync_first = self.press_syncs_agents();
        let shown = self.shown_click_view(view);
        if clicked {
            if sync_first {
                let mut now = frames.clone();
                now.extend(self.ghost_frames());
                now.extend(self.link_frames(&frames));
                self.sync(inner, scene, &now, mod2x)?;
            }
            self.apply_clicks(inner, &shown);
        }
        // The presses are picked; a left press no agent took
        // is the walk's left button from here (`MouseWalk::press_picked`).
        self.mouse.press_picked();
        // The press gives the keys their control back, after the click's walk to
        // the point took it (the client's order).
        if self.mouse.button_went_down(self.observing) {
            self.walker_mut().on_button_down();
        }
        self.pointer_frame(inner, view);
        self.hover_frame(inner, view);
        let picked = Instant::now();
        self.stage_times.pick = self
            .stage_times
            .pick
            .saturating_add(picked.saturating_duration_since(began));
        self.kinds = frames
            .iter()
            .map(|f| (f.agent_id, f.kind.clone()))
            .collect();
        // The drops' sparkles (`view_qol`).
        self.sparkle_drops(inner, &frames);
        // The characters in water (`eden_client::wading`).
        self.wade_frame(inner, &frames);
        // The emotes' links and dancers (`emote_fx`).
        self.emote_frame(inner);
        // The quest NPCs' bangs (`npc_bang`).
        self.bang_frame(inner);
        // The agent view's frame: the trigger queue (a ghost whose time came
        // goes, and its callback runs), then the ghosts' models animate. A
        // fired ghost stops emitting and lives out its particles' tail, every
        // kind alike.
        let world = &mut self.world;
        self.walk.marker.advance(&mut self.ghosts, dt, |id| {
            world.stop_emitting(ghost_agent_id(id))
        });
        self.follow_ghosts();
        self.fly_projectiles(dt);
        let linked = self.link_frames(&frames);
        frames.extend(self.ghost_frames());
        frames.extend(linked);
        {
            let _zone = eden_render::profile::zone("agents: sync");
            self.sync(inner, scene, &frames, mod2x)?;
        }
        let synced = Instant::now();
        self.stage_times.sync = self
            .stage_times
            .sync
            .saturating_add(synced.saturating_duration_since(picked));
        self.effect_frame(inner, scene, dt)?;
        self.selection_frame(dt);
        self.debug_cast_frame(inner);
        self.viewer_frame(inner, scene, dt);
        // A placed ghost's emitters ride the frame and tick it is posed at
        // (`pose_frame`), not its placement.
        let report_ghosts = self
            .debug_cast
            .as_ref()
            .is_some_and(|c| c.frames % DEBUG_CAST_PARTICLE_FRAMES == 0);
        for (id, ghost) in self.ghosts.iter() {
            if report_ghosts {
                eden_base::report(&format_args!(
                    "cast: ghost {}: tick {:?}, linked {}",
                    ghost_agent_id(id),
                    ghost.tick(),
                    ghost.link_frame().is_some()
                ));
            }
            super::aura_link::place_ghost(&mut self.world, ghost_agent_id(id), ghost);
        }
        let pool = scene.prepare_workers().map(ScenePool);
        let workers = pool
            .as_ref()
            .map(|pool| -> &dyn eden_client::agent_model::workers::AgentWorkers { pool });
        self.cull_working_set(vis);
        let advancing = Instant::now();
        {
            let _zone = eden_render::profile::zone("agents: world advance");
            self.world.advance_on(dt, workers);
        }
        if let Some(t) = self.stage_times.pose_parts.get_mut(0) {
            *t = t.saturating_add(advancing.elapsed());
        }
        // Of it, the links' serial step.
        if let Some(t) = self.stage_times.pose_parts.get_mut(3) {
            *t = t.saturating_add(self.world.advance_split()[1]);
        }
        self.advance_streaks(dt);
        let stepping = Instant::now();
        self.footstep_frame(inner);
        self.stage_times.footsteps = self
            .stage_times
            .footsteps
            .saturating_add(stepping.elapsed());
        let (eye, target) = (view.camera.eye, view.camera.target);
        self.world
            .set_view([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        let stale = {
            let _zone = eden_render::profile::zone("agents: pose");
            self.lod_frame(scene, eye);
            self.pose_frame(scene)
        };
        let posed = synced.elapsed();
        self.stage_times.pose = self.stage_times.pose.saturating_add(posed);
        self.stage_times.drawn = self.drawn_poses.len();
        if clicked && timing_reports() {
            eden_base::report(&format_args!(
                "click frame: agent pick {:.2} ms, sync {:.2} ms, pose {:.2} ms ({} agents)",
                picked.saturating_duration_since(began).as_secs_f64() * 1000.0,
                synced.saturating_duration_since(picked).as_secs_f64() * 1000.0,
                posed.as_secs_f64() * 1000.0,
                self.drawn_poses.len()
            ));
        }
        self.viewpoint_fade(scene, eye, target);
        // Texture-animated agent parts: re-staged at each
        // agent's sequence time, the global clock advanced by `dt`.
        if let Some(stages) = self.stages.as_mut() {
            let world = &self.world;
            stages.uv.advance(
                scene,
                (dt, None),
                |_, _| true,
                |agent| {
                    let id = u32::try_from(agent).ok()?;
                    world.pose_tick(id)
                },
            );
        }
        self.model_clock += dt;
        self.feed_dx9s(scene);
        self.load_streak_textures(inner, scene);
        self.load_loot_ring_texture(inner, scene);
        self.feed_particles(scene);
        // The scene dropped our parts (a rebuilt window re-uploads the map):
        // forget the handles and draw again from the next frame.
        if stale {
            *self = self.rebuilt();
        }
        Ok(())
    }

    /// This view for a rebuilt window: what holds no handle into the dropped
    /// scene, the rest at its start.
    pub(super) fn rebuilt(&mut self) -> Self {
        Self {
            synthetic: self.synthetic.take(),
            walk: std::mem::take(&mut self.walk),
            ghosts: std::mem::take(&mut self.ghosts),
            // The kept ghosts' auras, the effects still waiting, and the
            // effect table (no GPU handles in them).
            auras: std::mem::take(&mut self.auras),
            // The drops' sparkle ghosts are kept too.
            view_qol: std::mem::take(&mut self.view_qol),
            // The emotes' ghosts are kept too.
            emote_fx: std::mem::take(&mut self.emote_fx),
            // The bangs' ghosts are kept too.
            npc_bangs: std::mem::take(&mut self.npc_bangs),
            // An issued offline `174` is not issued again.
            avatar_demo: std::mem::take(&mut self.avatar_demo),
            projectiles: std::mem::take(&mut self.projectiles),
            streaks: std::mem::take(&mut self.streaks),
            waiting_effects: std::mem::take(&mut self.waiting_effects),
            effects: std::mem::take(&mut self.effects),
            // What a cinematic hid or faded stays so until it says otherwise.
            weapons_hidden: std::mem::take(&mut self.weapons_hidden),
            fades: std::mem::take(&mut self.fades),
            clicks: std::mem::take(&mut self.clicks),
            keys: std::mem::take(&mut self.keys),
            session: self.session.take(),
            session_instance: self.session_instance,
            // The walk, with the navmesh the map's load gave it.
            session_player: std::mem::take(&mut self.session_player),
            // Every agent and model is loaded again; a dead agent stays dead.
            world: self.world.emptied(),
            // Read at the map's load, and never again.
            sight: std::mem::take(&mut self.sight),
            env_cube: self.env_cube.take(),
            halves_shader_light: self.halves_shader_light,
            footstep_sounds: self.footstep_sounds.take(),
            intrinsic_sounds: self.intrinsic_sounds.take(),
            contact_sounds: self.contact_sounds.take(),
            // Who stands in the water, and the kept ghost of each.
            wading: std::mem::take(&mut self.wading),
            wade_ghosts: std::mem::take(&mut self.wade_ghosts),
            wade_pending: std::mem::take(&mut self.wade_pending),
            // The explorer's names (the session's come back each frame).
            names: std::mem::take(&mut self.names),
            dev: self.dev,
            mouse: self.mouse,
            facings: std::mem::take(&mut self.facings),
            camera: self.camera.take(),
            selection: self.selection,
            forced_hover: self.forced_hover,
            reported: true,
            ..Self::default()
        }
    }

    /// Agent `id`'s parts drawn back to front among themselves are keyed by
    /// their own bounds under the frame's `palettes`: every part is posed with
    /// the agent's one box, so their painter distances tie.
    pub(super) fn sibling_bounds(
        &self,
        scene: &mut eden_render::Scene,
        id: u32,
        palettes: &[Vec<eden_client::props::animation::PaletteRows>],
    ) {
        let Some((_, index)) = self.world.placement(id) else {
            return;
        };
        let Some(siblings) = self.siblings.get(&index) else {
            return;
        };
        let parts = self.layer.parts_of(id);
        let part = |i: usize| parts.get(i).map(|&(_, part)| part);
        siblings.key(scene, &part, palettes);
    }

    /// The viewpoint agent's fade this frame
    /// (`eden_client::walk::camera::viewpoint_opacity`): the local player
    /// fades out as the camera closes in from 65 to 55 units and is not drawn
    /// nearer (first person), through `Scene::set_opacity` (its `draw_gate`).
    /// `eye`/`target` are the frame's camera: the follow camera's smoothed pair
    /// while it holds the view.
    ///
    /// Then every drawn agent, its linked items with it, takes
    /// the agent's distance fade on that opacity
    /// (`eden_client::walk::camera::agent_distance_opacity`, 4,750..5,000 from
    /// the eye) instead of popping at the draw's edge.
    pub(super) fn viewpoint_fade(
        &mut self,
        scene: &mut eden_render::Scene,
        eye: [f32; 3],
        target: [f32; 3],
    ) {
        use eden_client::walk::camera::{VIEWPOINT_OPAQUE, agent_distance_opacity};
        // Every drawn agent is set each frame, so a viewpoint the control
        // left (the dev menu's party select) is drawn whole again.
        let player = self.player_id();
        let viewpoint = eden_client::walk::camera::viewpoint_opacity(eye, target);
        // First person while the viewpoint's opacity is 0.
        let first_person = viewpoint == 0;
        if let Some(set) = self.synthetic.as_mut() {
            set.set_first_person(first_person);
        } else if let Some(session) = self.session.as_ref() {
            let _ = session.with_world(|w| w.set_first_person(first_person));
        }
        let drawn: Vec<u32> = self.layer.agents().collect();
        for id in drawn {
            // A linked item fades with its agent; a ghost is not an agent.
            let owner = if id >= LINK_ID_BASE {
                link_of(id).map(|(agent, _)| agent)
            } else {
                (id < GHOST_ID_BASE).then_some(id)
            };
            let Some(owner) = owner else {
                continue;
            };
            // A statement-37 fade's byte while its
            // cinematic override is on (the cinematic opacity override;
            // assumed to win over the viewpoint fade).
            let cinematic = self.fades.get(&owner).filter(|f| f.overrides());
            let own = if let Some(fade) = cinematic {
                fade.opacity()
            } else if Some(owner) == player {
                viewpoint
            } else {
                VIEWPOINT_OPAQUE
            };
            let opacity = self.world.placement(owner).map_or(own, |(placement, _)| {
                agent_distance_opacity(eye, placement.position, own)
            });
            let alpha = f32::from(opacity) / f32::from(VIEWPOINT_OPAQUE);
            for (_, part) in self.layer.parts_of(id) {
                let _live = scene.set_opacity(part, alpha);
            }
        }
    }
}

#[cfg(test)]
mod dt_tests {
    use super::{Instant, wall_dt};

    /// After a ten-minute minimise the first frame steps the whole ten
    /// minutes; an ordinary frame keeps its own time; a clock that steps
    /// back gives 0. **Fails if** the step is capped.
    #[test]
    fn a_long_gap_passes_whole() {
        let last = Instant::now();
        let later = |ms| {
            last.checked_add(std::time::Duration::from_millis(ms))
                .expect("a time")
        };
        let gap = wall_dt(last, later(600_000));
        assert!((gap - 600.0).abs() < 1e-3, "{gap}");
        let frame = wall_dt(last, later(16));
        assert!((frame - 0.016).abs() < 1e-4, "{frame}");
        assert_eq!(wall_dt(later(16), last).to_bits(), 0.0_f32.to_bits());
    }
}
