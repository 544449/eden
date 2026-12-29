//! The session's controlled agent as the viewer's local player: the walk
//! keys, the click and the follow camera drive the
//! agent `34 Reporter` names (`ui_flow::session_world`'s `set_controlled`,
//! the reporter's agent), as they drive the synthetic set's
//! player.
//!
//! The walk behaves as the client's: the walk controller
//! (`eden_client::walk::Walker`) and the click's
//! move order (`World::order_move`) run on the session's
//! world (`Replica::View`, the worker's), whose drawn copy they predict; the
//! orders they return are queued for the worker, which sends them on the game
//! link (`CtoS 61` / `62` / `64` / `71`, the existing sends).
//! Nothing here sends by itself and nothing stands in for the server: the
//! server's answer arrives as the agent's movement messages.
//!
//! **The clock**: the walk's `now_ms` is milliseconds
//! since this player was made (its timers compare differences only).

use std::time::Instant;

use eden_client::session::flow::MoveCommand;
use eden_client::walk::{WalkKeys, Walker};
use eden_client::world::{AgentId, OrderMove};
use eden_pathing::MapPoint;
use eden_pathing::navmesh::Navmesh;

use eden_session::session_world::SessionWorld;

/// The session player's walk state (see the module docs).
#[derive(Debug)]
pub(super) struct SessionPlayer {
    walker: Walker,
    keys: WalkKeys,
    /// The camera's vector (the follow camera's), else the player's facing.
    camera: Option<[f32; 2]>,
    /// The instance map's navmesh, the walk's and the click's path queries;
    /// `None`: the straight line.
    navmesh: Option<Navmesh>,
    started: Instant,
    /// The controlled agent, while it is in the world (this frame's).
    pub(super) agent: Option<u32>,
    /// What [`SessionPlayer::note`] said last, so it says each change once.
    noted: Option<(u64, Option<u32>, &'static str)>,
    /// A player's order took control from the walk keys and still
    /// holds it for its approach ([`SessionPlayer::order_took_control`]).
    order_held: bool,
}

impl Default for SessionPlayer {
    fn default() -> Self {
        Self {
            walker: Walker::default(),
            keys: WalkKeys::default(),
            camera: None,
            navmesh: None,
            started: Instant::now(),
            agent: None,
            noted: None,
            order_held: false,
        }
    }
}

impl SessionPlayer {
    /// The instance map's navmesh for the walk and the click.
    pub(super) fn set_navmesh(&mut self, navmesh: Option<Navmesh>) {
        self.navmesh = navmesh;
    }

    /// The instance map's navmesh, `None`: the straight line; its blocked
    /// planes first re-read from `world`'s kept `273` records
    /// (`SessionWorld::sync_navmesh`), which may predate this navmesh.
    pub(super) fn navmesh(&mut self, world: &SessionWorld) -> Option<&Navmesh> {
        if let Some(navmesh) = self.navmesh.as_mut() {
            world.sync_navmesh(navmesh);
        }
        self.navmesh.as_ref()
    }

    /// A new instance: the walk starts afresh (its last target and desired
    /// direction were the old world's).
    pub(super) fn restart(&mut self) {
        self.walker = Walker::default();
        self.agent = None;
        self.order_held = false;
    }

    /// Milliseconds since this player was made.
    fn now_ms(&self) -> u32 {
        u32::try_from(self.started.elapsed().as_millis()).unwrap_or(u32::MAX)
    }

    /// The keys held this frame, the camera's forward vector, and where the
    /// pointer meets the ground (the click-hold steering).
    pub(super) fn set_inputs(
        &mut self,
        keys: WalkKeys,
        camera: Option<[f32; 2]>,
        pointer_ground: Option<[f32; 2]>,
    ) {
        self.keys = keys;
        self.camera = camera;
        self.walker.set_pointer_ground(pointer_ground);
    }

    /// The walk controller's frame on `world` (before the
    /// agents advance); its sends are queued for the link.
    pub(super) fn walk(&mut self, world: &SessionWorld, dt: f32) {
        let now = self.now_ms();
        if let Some(navmesh) = self.navmesh.as_mut() {
            world.sync_navmesh(navmesh);
        }
        if self.order_held && !self.walker.client_control_removed() {
            self.order_held = false;
            tracing::info!(
                keys = ?self.keys,
                "engage: control returned after the order (a new walk key or game-view \
                 press): the held keys walk again and replace its approach"
            );
        }
        let (walker, keys, camera, navmesh) = (
            &mut self.walker,
            self.keys,
            self.camera,
            self.navmesh.as_ref(),
        );
        let sent = world.with_world(|w| match navmesh {
            Some(nav) => walker.advance(w, keys, dt.max(0.0), now, camera, &nav.query()),
            None => walker.advance(
                w,
                keys,
                dt.max(0.0),
                now,
                camera,
                &eden_pathing::StraightLine,
            ),
        });
        match sent {
            Some(Ok(sends)) => world.push_moves(sends.into_iter().map(MoveCommand::from)),
            Some(Err(error)) => tracing::debug!(%error, "session player: the walk was refused"),
            None => {}
        }
    }

    /// A walk click (a move order) on `world`: the prediction,
    /// and its `CtoS 62` queued for the link.
    pub(super) fn order_move(
        &mut self,
        world: &SessionWorld,
        dest: MapPoint,
    ) -> Result<OrderMove, String> {
        let navmesh = self.navmesh(world);
        let order = world
            .with_world(|w| match navmesh {
                Some(nav) => w.order_move(dest, &nav.query()),
                None => w.order_move(dest, &eden_pathing::StraightLine),
            })
            .ok_or_else(|| "the session's world is gone".to_owned())?
            .map_err(|error| error.to_string())?;
        if let Some(send) = order.send {
            world.push_moves([MoveCommand::To(send)]);
        }
        Ok(order)
    }

    /// A ground click's walk to the point:
    /// control taken from the walk keys ([`Self::drop_own_control`]),
    /// then [`Self::order_move`]
    /// (`eden_client::agent_model::synthetic::SyntheticAgents::walk_to_point`).
    pub(super) fn walk_to_point(
        &mut self,
        world: &SessionWorld,
        dest: MapPoint,
    ) -> Result<OrderMove, String> {
        self.order_held = false;
        self.drop_own_control(world);
        self.order_move(world, dest)
    }

    /// Takes control from the walk keys: autorun off and the walk stops,
    /// sending nothing. A walk to a point does it before its move, and the
    /// player's attack / follow / interact / pickup / use orders before
    /// their send.
    pub(super) fn drop_own_control(&mut self, world: &SessionWorld) {
        self.keys.autorun = false;
        self.walker.drop_own_control();
        self.walk(world, 0.0);
    }

    /// An attack / follow / interact / pickup / use order took
    /// control ([`Self::drop_own_control`]); the log names the keys
    /// held then, and [`Self::walk`] says when a key or press ends the hold.
    pub(super) fn order_took_control(&mut self, world: &SessionWorld) {
        tracing::info!(keys = ?self.keys, "engage: the order took the client control");
        self.drop_own_control(world);
        self.order_held = true;
    }

    /// A stop order from the cancel action (Escape): the drawn
    /// copy stops and its `CtoS 71` is queued (`World::order_stop`; nothing
    /// while it stands).
    pub(super) fn order_stop(world: &SessionWorld) {
        match world.with_world(eden_client::world::World::order_stop) {
            Some(Ok(Some(stop))) => {
                world.push_moves([MoveCommand::from(eden_client::walk::WalkSend::Stop(stop))]);
            }
            Some(Err(error)) => tracing::debug!(%error, "session player: the stop was refused"),
            Some(Ok(None)) | None => {}
        }
    }

    /// A press reached the walk: its time stamp ([`Walker::on_mouse_down`]).
    pub(super) fn mouse_down(&mut self) {
        let now = self.now_ms();
        self.walker.on_mouse_down(now);
    }

    /// The walk controller (the follow camera reads it).
    pub(super) const fn walker_mut(&mut self) -> &mut Walker {
        &mut self.walker
    }

    /// The controlled agent's drawn facing, the walk's seed before the
    /// camera exists.
    pub(super) fn facing(&self, world: &SessionWorld) -> Option<[f32; 2]> {
        let id = AgentId(self.agent?);
        world
            .with_world(|w| w.motion(id).map(|m| m.direction))
            .flatten()
    }

    /// Says once per change, for the live log: whether the controlled agent
    /// `reported` (`34`) is in instance `instance`'s world and drawn, or why
    /// not. Numbers and fixed words only.
    pub(super) fn note(&mut self, instance: u64, reported: Option<u32>, state: &'static str) {
        let now = (instance, reported, state);
        if self.noted == Some(now) {
            return;
        }
        self.noted = Some(now);
        match reported {
            Some(agent) => eden_base::report(&format_args!(
                "session player: agent {agent} (34 Reporter), instance {instance}: {state}"
            )),
            None => eden_base::report(&format_args!(
                "session player: instance {instance}: no 34 Reporter yet"
            )),
        }
    }
}
