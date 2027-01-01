//! The pointer on the world: clicks applied, the own position, the pointer frame and release,
//! hovering.

use super::input::{ClickView, report_click, stamp_press};
use super::{
    ClickOutcome, GhostView, HoverPointer, Inner, Instant, Live, Order, PickCamera, hover_step,
    mouse_walk, pick_agent_with, posed_model, tag_hover_step, timing_reports,
};

impl Live {
    /// This frame's clicks through `view`.
    #[allow(clippy::too_many_lines, reason = "one click sequence")]
    pub(super) fn apply_clicks(&mut self, inner: &Inner, view: &ClickView) {
        let Some(pick) = inner.pick.as_deref() else {
            self.clicks.clear();
            eden_base::report(&format_args!("click: no pick for this map"));
            return;
        };
        // While a cinematic plays no press picks an agent
        // (the UI is hidden, [`set_cinematic`]) nor walks (a cinematic's start
        // stops autorun and hides the game controls; assumed for the walk).
        if self.cinematic {
            if !self.clicks.is_empty() {
                eden_base::report(&format_args!("click: a cinematic plays; no pick, no walk"));
            }
            self.clicks.clear();
            return;
        }
        // A detached view's press picks nothing and walks
        // nowhere (no `193`, no `62`, no interact, no world drop).
        if self.detached {
            self.clicks.clear();
            return;
        }
        if self.world_drop {
            // A drop (a compass flag, a skill's removal) at the ground
            // under the press; no agent pick, no walk.
            if let Some((pixel, _)) = std::mem::take(&mut self.clicks).into_iter().next() {
                let ndc = PickCamera::pixel_ndc(pixel, view.window);
                let hit = view
                    .camera
                    .ray(ndc)
                    .and_then(|ray| pick.intersection(ray.origin, ray.dir));
                self.world_drop_point = Some(hit.map(|(h, _)| [h[0], h[1]]));
            }
            return;
        }
        let targets_began = Instant::now();
        // The frame's targets, out of their cell while the clicks mutate
        // the view, and back in after for the hover.
        self.agent_targets();
        let (agents, posed) = self.targets.take().unwrap_or_default();
        if timing_reports() {
            eden_base::report(&format_args!(
                "click: {} agent targets in {:.2} ms",
                agents.len(),
                targets_began.elapsed().as_secs_f64() * 1000.0
            ));
        }
        let own = self.own_position();
        let mut agent_last = false;
        for (pixel, double) in std::mem::take(&mut self.clicks) {
            let ndc = PickCamera::pixel_ndc(pixel, view.window);
            let Some(ray) = view.camera.ray(ndc) else {
                eden_base::report(&format_args!("click {pixel:?}: the camera is degenerate"));
                continue;
            };
            // Fields, not `self`: the walk below borrows `self.walk` mutably.
            let (world, drawn) = (&self.world, &self.drawn_poses);
            let model_hit = |i: usize, t_max: f32| {
                posed
                    .get(i)?
                    .cone_hit(ray, t_max, || posed_model(world, drawn, agents.get(i)?.id))
            };
            // Observing, or mouse walking off ([`apply_mouse_prefs`]): the
            // agent pick only; a press it misses ends there, as a miss with no
            // walk down ([`mouse_walk::ground_click_walks`]).
            if !mouse_walk::ground_click_walks(self.observing, self.mouse_walk_off) {
                let outcome = pick_agent_with(ray, pick, &agents, model_hit, own)
                    .map_or(ClickOutcome::Miss, ClickOutcome::Agent);
                if let ClickOutcome::Agent(id) = outcome {
                    self.select_target(id);
                    if let Some(camera) = self.camera.as_mut() {
                        camera.on_mouse_select();
                    }
                    self.agent_clicks.push((id, double));
                }
                // No walk mouse-down: the left bit stays clear, as after
                // an agent press.
                agent_last = true;
                report_click(pixel, ndc, outcome, None, None);
                continue;
            }
            let mut ghosts = GhostView {
                ghosts: &mut self.ghosts,
                model: inner.marker_model.as_ref(),
                ui_visible: true,
            };
            // The player's walk shares the last-walk record with the click's dedup.
            let session_walks = self.session.is_some() && self.session_player.agent.is_some();
            let outcome = match self.synthetic.as_mut() {
                Some(set) => self.walk.click_shared_with(
                    ray,
                    pick,
                    &agents,
                    model_hit,
                    own,
                    &mut ghosts,
                    set.walker_mut().last_walk_mut(),
                ),
                None if session_walks => self.walk.click_shared_with(
                    ray,
                    pick,
                    &agents,
                    model_hit,
                    own,
                    &mut ghosts,
                    self.session_player.walker_mut().last_walk_mut(),
                ),
                None => {
                    self.walk
                        .click_models_with(ray, pick, &agents, model_hit, own, &mut ghosts)
                }
            };
            stamp_press(self.synthetic.as_mut(), outcome);
            if session_walks && !matches!(outcome, ClickOutcome::Agent(_)) {
                self.session_player.mouse_down();
            }
            agent_last = matches!(outcome, ClickOutcome::Agent(_));
            let ordered = match outcome {
                ClickOutcome::Agent(id) => {
                    self.select_target(id);
                    if let Some(camera) = self.camera.as_mut() {
                        camera.on_mouse_select();
                    }
                    // The game's agent selection: the default world action follows.
                    self.agent_clicks.push((id, double));
                    None
                }
                ClickOutcome::Walk {
                    dest,
                    order: Order::Send,
                } => {
                    if let Some(camera) = self.camera.as_mut() {
                        camera.on_mouse_move();
                    }
                    // The walk to the point: autorun off, the
                    // walk's frame, then the order.
                    Some(self.walk_to_point(dest))
                }
                ClickOutcome::Walk { .. } | ClickOutcome::Miss => None,
            };
            let marker = self.walk.marker.ghost().and_then(|id| self.ghosts.get(id));
            report_click(pixel, ndc, outcome, marker.map(|g| g.position), ordered);
        }
        if timing_reports() {
            eden_base::report(&format_args!(
                "click: pick done at {:.2} ms, {} of {} models posed",
                targets_began.elapsed().as_secs_f64() * 1000.0,
                posed.iter().filter(|p| p.is_built()).count(),
                posed.len()
            ));
        }
        self.targets = std::cell::OnceCell::from((agents, posed));
        if agent_last {
            self.mouse.agent_press();
        }
    }

    /// The camera a queued click is cast through: the one the last frame was
    /// drawn with, the picture the press was made on (as in the client,
    /// before the next frame moves or turns the camera); the first
    /// frame, its own. `view`, this frame's, is kept for the next frame.
    pub(super) fn shown_click_view(&mut self, view: &ClickView) -> ClickView {
        self.shown_view.replace(*view).unwrap_or(*view)
    }

    /// Whether this frame's presses sync the agents to this frame first: only
    /// before any frame was drawn (a scripted first-frame click). Otherwise a
    /// press tests the agents where the frame on screen drew them, as in the
    /// client, not where
    /// the next frame will move a running foe. Read before
    /// [`Live::shown_click_view`] keeps this frame's camera.
    pub(super) const fn press_syncs_agents(&self) -> bool {
        self.shown_view.is_none()
    }

    /// The agent pick's floor: the player's own agent, where it stands.
    pub(super) fn own_position(&self) -> Option<[f32; 3]> {
        let player = self.player_id()?;
        self.world
            .placement(player)
            .map(|(placement, _)| placement.position)
    }

    /// The pointer's ground for the walk's click-hold steering: while the
    /// left button is down, the map under the pointer through this frame's
    /// camera; over a game
    /// frame or an egui panel the last point stands.
    pub(super) fn pointer_frame(&mut self, inner: &Inner, view: &ClickView) {
        if self.pointer_released() {
            return;
        }
        if let (HoverPointer::Over { pixel, .. }, Some(pick)) =
            (self.pointer, inner.pick.as_deref())
            && let Some(ray) = view.camera.ray(PickCamera::pixel_ndc(pixel, view.window))
        {
            self.pointer_ground = pick
                .intersection(ray.origin, ray.dir)
                .map(|([x, y, _], _)| [x, y]);
        }
    }

    /// [`Live::pointer_frame`]'s release: with the left button up the
    /// steering has no ground (`true`).
    pub(super) fn pointer_released(&mut self) -> bool {
        let up = self.mouse.walk_bits(self.observing) & eden_client::walk::MOUSE_WALK_LEFT == 0;
        if up {
            self.pointer_ground = None;
        }
        up
    }

    /// The world's hover: every fourth
    /// frame, the agent under the pointer through the click's pick,
    /// set only while no mouse button is held. Off the map
    /// the hover stays ([`HoverPointer::Elsewhere`]).
    pub(super) fn hover_frame(&mut self, inner: &Inner, view: &ClickView) {
        // The agent view's UI is hidden while a cinematic plays.
        if self.cinematic || self.detached {
            self.hover = None;
            return;
        }
        let mut counter = self.hover_counter;
        // A new target is the hover until the pointer moves (`HoverPin`).
        let (hover, free) = self.hover_pin.frame(self.selection.agent, self.hover);
        // A tag's own focus.
        let (hover, free) = tag_hover_step(&mut self.tag_hover, self.tag_under, (hover, free));
        let pointer = if free {
            self.pointer
        } else {
            HoverPointer::Elsewhere
        };
        self.hover = hover_step(&mut counter, pointer, hover, |pixel| {
            let pick = inner.pick.as_deref()?;
            let ray = view.camera.ray(PickCamera::pixel_ndc(pixel, view.window))?;
            let (agents, posed) = self.agent_targets();
            let model_hit = |i: usize, t_max: f32| {
                posed.get(i)?.cone_hit(ray, t_max, || {
                    posed_model(&self.world, &self.drawn_poses, agents.get(i)?.id)
                })
            };
            pick_agent_with(ray, pick, agents, model_hit, self.own_position())
        });
        self.hover_counter = counter;
    }
}
