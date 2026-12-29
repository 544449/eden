//! The drawn player's walk and the follow camera: the walk fed to the player, the session walk, the follow frame, the observer's focus and the follow target.

use eden_client::walk::WalkKeys;
use eden_client::walk::camera::terrain::lift_over;
use eden_client::walk::camera::{DesiredDirection, Viewpoint};

use super::input::{CameraInput, OBSERVER_RAISE, ObserverPick, pad_walk};
use super::{FollowCamera, FollowTarget, Live, MapPick};

/// The observer camera turns no player.
pub(super) struct NoPlayer;

impl DesiredDirection for NoPlayer {
    fn desired(&self) -> Option<[f32; 2]> {
        None
    }
    fn set_desired(&mut self, _: [f32; 2]) {}
}

/// This frame's look (the mouse's, the pad's right `stick` and the
/// `touch`es), wheel and zoom drag on `camera`.
fn turn_camera(
    camera: &mut FollowCamera,
    dt: f32,
    input: CameraInput,
    (stick, touch): ([f32; 2], [f32; 2]),
    player: &mut dyn DesiredDirection,
) {
    // The client hands the stick's look (y negated unless the camera is
    // inverted) to the controller, past the camera's own inversion, which
    // `on_mouse_look` applies: undone here for the pad.
    let inverted = camera.is_inverted();
    let look = eden_client::walk::camera::gamepad::look_delta(stick, dt, inverted).map_or(
        input.look,
        |[x, y]| {
            let y = if inverted { -y } else { y };
            [input.look[0] + x, input.look[1] + y]
        },
    );
    let look = [look[0] + touch[0], look[1] + touch[1]];
    if look != [0.0, 0.0] {
        camera.on_mouse_look(look, player);
    }
    if input.wheel != 0.0 {
        camera.on_mouse_wheel(input.wheel, player);
    }
    if input.zoom != 0.0 {
        camera.on_mouse_zoom(input.zoom, input.height, player);
    }
}

impl Live {
    /// The local player's walk controller: the synthetic set's, else the
    /// session player's.
    pub fn walker_mut(&mut self) -> &mut eden_client::walk::Walker {
        match self.synthetic.as_mut() {
            Some(set) => set.walker_mut(),
            None => self.session_player.walker_mut(),
        }
    }

    /// The walk keys into the set's player, seeded with the follow camera's
    /// the camera's vector, else (no camera yet) the player's own facing
    /// (`walk_frame`).
    pub(super) fn feed_walk(&mut self) {
        // Detached, no stick and no held button walks (the
        // debug camera already released the walk keys).
        let (stick, mouse) = if self.detached {
            ([0.0; 2], 0)
        } else {
            // Observing, the stick is the free camera's.
            let stick = if self.observing {
                [0.0; 2]
            } else {
                self.left_stick()
            };
            (stick, self.mouse.walk_bits(self.observing))
        };
        if self.detached {
            self.pointer_ground = None;
        }
        let keys = pad_walk(
            stick,
            WalkKeys {
                mouse,
                camera_detached: self
                    .camera
                    .as_ref()
                    .is_some_and(FollowCamera::is_direction_detached),
                ..self.keys.walk_keys()
            },
        );
        if let Some(set) = self.synthetic.as_mut() {
            let seed = match self.camera.as_mut() {
                Some(camera) => Some(camera.walk_seed()),
                None => set.player_facing(),
            };
            set.set_walk_keys(keys, seed);
            set.set_pointer_ground(self.pointer_ground);
        } else if let Some(session) = self.session.as_ref() {
            let seed = match self.camera.as_mut() {
                Some(camera) => Some(camera.walk_seed()),
                None => self.session_player.facing(session),
            };
            self.session_player
                .set_inputs(keys, seed, self.pointer_ground);
        }
    }

    /// The touch stick's direction, else the pad's left one's.
    fn left_stick(&self) -> [f32; 2] {
        if self.touch_walk.iter().all(|&c| c == 0.0) {
            self.pad_sticks[0]
        } else {
            self.touch_walk
        }
    }

    /// The session player's walk (the walk's advance, before the agents advance,
    /// as the synthetic set's runs inside its step).
    pub(super) fn session_walk(&mut self, dt: f32) {
        if self.synthetic.is_none()
            && self.session_player.agent.is_some()
            && let Some(session) = self.session.as_ref()
        {
            self.session_player.walk(session, dt);
        }
    }

    /// One frame of the client's follow camera on the set's player
    /// (`walk_frame`): the mouse, the walk's mode and turn start, then
    /// the camera's advance. Its eye and look-at point; `None` while the walk
    /// does not hold the view (no player, or the free camera) or before the
    /// player is drawn.
    pub fn follow_frame(
        &mut self,
        dt: f32,
        input: CameraInput,
        pick: Option<&MapPick>,
    ) -> Option<([f32; 3], [f32; 3])> {
        // Observing, the client switches to the observer camera on the
        // viewpoint agent: the `409` agent (a gadget in an observed game) is
        // not followed; [`Live::observer_focus`] is.
        if self.observing {
            return None;
        }
        let target = self.follow_target()?;
        // The map sight state's array as the session's `273`s leave it,
        // taken for the frame (the camera borrows `self`).
        let mut sight = std::mem::take(&mut self.sight);
        if let Some(session) = self.session.as_ref() {
            session.sync_sight(&mut sight);
        }
        let ground = pick.and_then(|p| p.camera_ground_with(sight.states()));
        let follow = self.follow_on(dt, input, &target, ground.as_ref());
        self.sight = sight;
        follow
    }

    /// The observer's view this frame: the free camera's while it flies, else
    /// its camera's, else the view `from` where the ground lifts it.
    pub(super) fn observer_view(
        &mut self,
        dt: f32,
        input: CameraInput,
        pick: Option<&MapPick>,
        from: Option<([f32; 3], [f32; 3])>,
    ) -> Option<([f32; 3], [f32; 3])> {
        if self.observing {
            let stick = self.free_camera_keys(dt);
            if self.keys.debug_camera() {
                return self.free_frame(dt, (input, stick), pick, from);
            }
        }
        self.observer_frame(dt, input, pick, from)
            .or_else(|| self.free_view_over_ground(pick, from?))
    }

    /// **OURS**: observing, what starts and ends the free camera besides the
    /// keys' presses: a held Ctrl, the stick's first tilt, and the viewer's
    /// own choice of a viewpoint. The stick's debug bits.
    fn free_camera_keys(&mut self, dt: f32) -> u32 {
        use eden_client::keybinds::game_keys::debug_bits as bit;
        self.keys.hold_ctrl(dt);
        let tilt = pad_walk(self.left_stick(), WalkKeys::default());
        let stick = [
            (tilt.forward, bit::FORWARD),
            (tilt.backward, bit::BACK),
            (tilt.strafe_left, bit::LEFT),
            (tilt.strafe_right, bit::RIGHT),
        ]
        .into_iter()
        .filter(|&(held, _)| held)
        .fold(0, |bits, (_, bit)| bits | bit);
        let tilted = stick != 0;
        if tilted && !std::mem::replace(&mut self.observer_stick, tilted) {
            self.keys.set_debug_camera(true);
        }
        self.observer_stick = tilted;
        if self.chosen_viewpoint_shows(dt) && !self.detached {
            self.keys.set_debug_camera(false);
        }
        stick
    }

    /// Whether the viewpoint the viewer chose is the server's and drawn. A
    /// choice the server does not take in [`Self::PICK_WAIT_S`] is dropped.
    fn chosen_viewpoint_shows(&mut self, dt: f32) -> bool {
        let Some((pick, waited)) = self.observer_pick.take() else {
            return false;
        };
        let taken = match pick {
            ObserverPick::Auto => true,
            ObserverPick::Agent(agent) => self.observer_follow.is_some_and(|(a, _)| a == agent),
            ObserverPick::Marker(marker) => {
                self.observer_follow.is_none() && self.observer_marker_id == Some(marker)
            }
        };
        let shows = taken && self.observer_focus().is_some();
        let waited = if taken { 0.0 } else { waited + dt };
        if !shows && waited < Self::PICK_WAIT_S {
            self.observer_pick = Some((pick, waited));
        }
        shows
    }

    /// How long a chosen viewpoint waits for the server, seconds.
    const PICK_WAIT_S: f32 = 3.0;

    /// The match or the observer is left: its free camera ends there.
    pub(super) fn leave_free_camera(&mut self) {
        // A detached view keeps it on.
        self.keys.set_debug_camera(self.detached);
        self.observer_pick = None;
        self.observer_run = false;
        if let Some(camera) = self.camera.as_mut() {
            camera.forget_free();
        }
    }

    /// One frame of the observer's free camera (the debug camera's mover),
    /// from the observer camera's view or `from`; `stick`: the tilted stick's
    /// debug bits.
    fn free_frame(
        &mut self,
        dt: f32,
        (input, stick): (CameraInput, u32),
        pick: Option<&MapPick>,
        from: Option<([f32; 3], [f32; 3])>,
    ) -> Option<([f32; 3], [f32; 3])> {
        self.feed_shakes();
        let camera = self
            .camera
            .get_or_insert_with(|| FollowCamera::new(eden_mapdraw::map_controls::FOV_Y));
        if !camera.is_free() {
            let view = if self.observer_run {
                let (eye, look, _) = camera.get();
                (eye, look)
            } else {
                from?
            };
            camera.start_free(view);
        }
        self.observer_run = false;
        camera.set_debug_keys(self.keys.debug_bits() | stick, self.keys.debug_scale());
        let look = (self.pad_sticks[1], std::mem::take(&mut self.touch_look));
        turn_camera(camera, dt, input, look, &mut NoPlayer);
        camera.advance_free(dt, pick.and_then(MapPick::camera_ground).as_ref());
        let (eye, look, _) = camera.get();
        Some((eye, look))
    }

    /// **OURS**: observing, the free view (its eye and look-at point) lifted
    /// over the ground, the way it looks kept; `None` where it is clear.
    fn free_view_over_ground(
        &self,
        pick: Option<&MapPick>,
        (mut eye, mut look): ([f32; 3], [f32; 3]),
    ) -> Option<([f32; 3], [f32; 3])> {
        if !self.observing {
            return None;
        }
        let lift = lift_over(&pick?.camera_ground()?, eye);
        if lift >= 0.0 {
            return None;
        }
        eye[2] += lift;
        look[2] += lift;
        Some((eye, look))
    }

    /// One frame of the observer camera, taking over from the view `from`
    /// (its eye and look-at point). Its own; `None` with nothing to look at
    /// ([`Self::observer_focus`]): the view is then the free one.
    pub(super) fn observer_frame(
        &mut self,
        dt: f32,
        input: CameraInput,
        pick: Option<&MapPick>,
        from: Option<([f32; 3], [f32; 3])>,
    ) -> Option<([f32; 3], [f32; 3])> {
        let Some(point) = self.observer_focus() else {
            self.observer_run = false;
            return None;
        };
        let auto = self.observer_auto_on;
        let (agent, agents) = if auto {
            self.observer_auto_inputs()
        } else {
            (None, Vec::new())
        };
        self.feed_shakes();
        let camera = self
            .camera
            .get_or_insert_with(|| FollowCamera::new(eden_mapdraw::map_controls::FOV_Y));
        if !self.observer_run {
            if camera.is_free() {
                let (eye, look, _) = camera.get();
                camera.return_to((eye, look), point);
            } else {
                let (eye, look) = from?;
                camera.take_view(eye, look);
            }
            self.observer_run = true;
        }
        let look = (self.pad_sticks[1], std::mem::take(&mut self.touch_look));
        turn_camera(camera, dt, input, look, &mut NoPlayer);
        let ground = pick.and_then(MapPick::camera_ground);
        let viewpoint = Viewpoint { point, agent, auto };
        camera.advance_observer(dt, viewpoint, &agents, ground.as_ref());
        let (eye, look, _) = camera.get();
        Some((eye, look))
    }

    /// The auto camera's inputs: the observed agent's drawn position and team
    /// token, and every drawn agent's (ghosts left out; a team the session
    /// has no record of is `0`).
    pub(super) fn observer_auto_inputs(
        &self,
    ) -> (
        Option<([f32; 3], u32)>,
        Vec<eden_client::walk::camera::observer_auto::Agent>,
    ) {
        use eden_client::walk::camera::observer_auto::Agent;
        let Some((frames, _)) = self.prepared.as_ref() else {
            return (None, Vec::new());
        };
        let drawn: Vec<(u32, [f32; 3])> = frames
            .iter()
            .filter(|f| f.agent_id < super::GHOST_ID_BASE)
            .map(|f| (f.agent_id, f.placement.position))
            .collect();
        // One read of the session's world for every team.
        let teams: Vec<u32> = self
            .session
            .as_ref()
            .and_then(|s| {
                s.with_world_flags(|world, _| {
                    drawn
                        .iter()
                        .map(|&(id, _)| {
                            world
                                .identity(eden_client::world::AgentId(id))
                                .map_or(0, |(_, _, t)| t)
                        })
                        .collect()
                })
            })
            .unwrap_or_else(|| vec![0; drawn.len()]);
        let agents: Vec<Agent> = drawn
            .iter()
            .zip(&teams)
            .map(|(&(_, position), &team)| Agent { position, team })
            .collect();
        let followed = self.observer_follow.and_then(|(agent, _)| {
            let i = drawn.iter().position(|&(id, _)| id == agent)?;
            Some((agents.get(i)?.position, agents.get(i)?.team))
        });
        (followed, agents)
    }

    /// The observer camera's target this frame (the observer control's advance:
    /// the viewpoint agent's drawn position, `z − 100`); `None` with no
    /// viewpoint or before it is drawn.
    ///
    /// With a `173` marker instead
    /// (`set_observer_marker`), the marker's ground point `z − 100`
    /// (as the observer control starts: agent 0 →
    /// the marker's `x, y`, the map altitude at `xy` `− 100`).
    pub(super) fn observer_focus(&self) -> Option<[f32; 3]> {
        let Some((agent, _)) = self.observer_follow else {
            return self.observer_marker.map(|(point, _)| point);
        };
        let (frames, _) = self.prepared.as_ref()?;
        let [x, y, z] = frames
            .iter()
            .find(|f| f.agent_id == agent)?
            .placement
            .position;
        Some([x, y, z - OBSERVER_RAISE])
    }

    /// The drawn player as the camera follows it (the agent's position,
    /// the agent view's direction = the eased facing, the agent's height = scale × the
    /// bound-1 cylinder's `top − bottom`); `None` before it is drawn.
    pub fn follow_target(&self) -> Option<FollowTarget> {
        let id = self.player_id()?;
        // This frame's drawn player (`Live::simulate`), not last frame's.
        let (frames, _) = self.prepared.as_ref()?;
        let frame = frames.iter().find(|f| f.agent_id == id)?;
        // Not placed yet (its model still loading): no camera.
        // The client has no player agent before its model. Following the feet
        // until the model came, then easing up to the head, was the jump after
        // a map load. Off the window's worker (shots, tests) the old rule
        // holds: an unplaced player is followed at its feet.
        let placed = self.world.placement(id);
        if placed.is_none() && self.loads.in_background() {
            return None;
        }
        let model = placed.map(|(_, model)| model);
        // Bound 1 (`PICK_CYLINDER`); a model that would not load: height 0,
        // the camera aims at the feet.
        let height = model
            .and_then(|model| self.world.model(model))
            .map_or(0.0, |model| {
                let cylinder = model.pick_cylinder();
                cylinder.top - cylinder.bottom
            });
        Some(FollowTarget {
            position: frame.placement.position,
            facing: frame.placement.facing,
            height: height * frame.placement.scale,
            low: false,
            // The status word's dead bit.
            dead: self.world.status_word(id) & eden_client::agent_model::death::STATUS_DEAD != 0,
        })
    }

    /// [`Live::follow_frame`] on `target`, with no ground.
    #[cfg(test)]
    pub(super) fn follow(
        &mut self,
        dt: f32,
        input: CameraInput,
        target: &FollowTarget,
    ) -> Option<([f32; 3], [f32; 3])> {
        self.follow_on(dt, input, target, None)
    }

    /// [`Live::follow_frame`] on `target`, the eye kept clear of `ground`.
    pub(super) fn follow_on(
        &mut self,
        dt: f32,
        input: CameraInput,
        target: &FollowTarget,
        ground: Option<&eden_client::walk::camera::CameraGround<'_>>,
    ) -> Option<([f32; 3], [f32; 3])> {
        if !self.has_player() {
            return None;
        }
        self.feed_shakes();
        let walker = match self.synthetic.as_mut() {
            Some(set) => set.walker_mut(),
            None => self.session_player.walker_mut(),
        };
        let camera = self
            .camera
            .get_or_insert_with(|| FollowCamera::new(eden_mapdraw::map_controls::FOV_Y));
        self.observer_run = false;
        camera.end_observer(walker.desired());
        // The camera's debug mode follows the toggle; its keys drive it.
        camera.set_debug(self.keys.debug_camera(), walker.desired());
        // The camera's death mode follows the player's dead bit (dying and
        // resurrection also stop the autorun).
        if camera.set_dead(target.dead, target.facing) {
            self.keys.stop_auto();
        }
        camera.set_debug_keys(self.keys.debug_bits(), self.keys.debug_scale());
        let look = (self.pad_sticks[1], std::mem::take(&mut self.touch_look));
        turn_camera(camera, dt, input, look, walker);
        if walker.look_started() {
            camera.on_keyboard_look();
        }
        camera.set_walking(walker.active(), walker.desired());
        camera.advance_on(dt, Some(target), walker, ground);
        let (eye, look, _) = camera.get();
        Some((eye, look))
    }
}
