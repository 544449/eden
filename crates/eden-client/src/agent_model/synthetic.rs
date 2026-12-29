//! A synthetic agent set driven through the world model, for the offline
//! viewer.
//!
//! The agents are **world agents**: a script issues the same [`WorldEvent`]s
//! a game server would -- `Connect`, one `Create` per agent, then
//! `UpdateMovePath` to the far end of its segment and back, with a pause at
//! each end -- into a [`Replica::View`] [`World`] advanced on frame time, and
//! the viewer draws the world's [`WorldSnapshot`]. So the synthetic path
//! exercises exactly the join the live one will use; only the event source
//! differs.
//!
//! The model each agent draws is looked up by its tagged model id in an
//! [`AgentKinds`] table, as a live client would fill it from
//! `NPC_UPDATE_PROPERTIES` (86) and the player records.
//!
//! The script is a **pure function of time**, and the world is advanced in
//! the script's own event times, so a headless shot at `EDEN_ANIM_T` is a
//! function of its inputs. The speeds are chosen to land in the selector's
//! speed bands (below 150, and 288).
//!
//! **The script is also the server's clock.** The view's frame clock
//! (`world::tracker`, the client's async elapsed-time adjust) trims its
//! rate by the drift the last `30 Advance` measured and ramps to a stop with
//! no `Advance` for 1250-3250 ms. So time reaches the world in
//! [`ADVANCE_MS`] ticks, each an `Advance` followed by the same frame time:
//! the drift is one tick, the rate stays `32/32`, and the view runs exactly on
//! script time however the caller slices its frames.
//!
//! # On a navmesh
//!
//! [`SyntheticAgents::on_navmesh`] keeps every agent on the loaded map's
//! navmesh, as a server would: each segment end off the mesh is moved into
//! the nearest walkable cell, the way out is the pathing API's
//! map-level path search ([`path_to_point`]) and each waypoint is one
//! `UpdateMovePath` leg, so every leg is a straight run the funnel already
//! proved walkable. The way back is a second search, or the way out reversed
//! when that one does not end at home. The world is then advanced and fed
//! with the navmesh's [`eden_pathing::PathQuery`]
//! ([`crate::map_content::path::apply_on`], [`crate::map_content::path::advance_view_on`]),
//! so the playback's 25-unit snap is a path distance.
//!
//! An agent whose ends find no walkable cell stands where it was created; one
//! with no path stands at home. The placement and the schedule are Eden's
//! script; the queries they call are the client's.
//!
//! [`SyntheticAgents::around`] — no navmesh — is the documented fallback for
//! a map without one (`crate::map_content::path`): the straight segments, and the
//! straight line in the world's queries.
//!
//! # The local player
//!
//! The set's first player kind is the world's local player
//! (`World::set_local_player`): it has no script and moves only when ordered
//! ([`SyntheticAgents::order_move`], the click's move-position order),
//! with the set standing in for the server's answer.
//!
//! **Eden's dev menu** (nothing sent): a party select may hand the local player
//! role to a standing agent ([`SyntheticAgents::set_controlled`]), the old
//! player then standing where it is.

use eden_assets::map::Trapezoid;
use eden_pathing::navmesh::Navmesh;
use eden_pathing::{
    MapPoint, PathMap, PathOutcome, SearchLimits, StraightLine, TrapId, dist_to_trapezoid_sq,
    path_to_point, path_walkable,
};

use super::{AgentKind, AgentKinds};
use crate::map_content::path::{advance_view_on, apply_on};
use crate::walk::{WalkKeys, WalkSend, Walker};
use crate::world::control::DIRECTION_MAX_POINTS;
use crate::world::{
    AgentId, MovePaths, OrderMove, Replica, Spawn, World, WorldError, WorldEvent, WorldSnapshot,
};

/// The model file ids the synthetic set uses when none are given: single-file
/// models whose skeletons resolve idle (2), walk (17) and run (24) locally
/// (measured over the retail archive).
///
/// **Archive-specific**: ids are baseIds, and what one decodes to differs
/// between the container and an older archive.
pub const DEFAULT_NPC_MODELS: [u32; 6] = [270_415, 270_677, 16_689, 17_253, 29_137, 312_104];

/// The instance age the script's `Connect` seeds, ms.
const START_MS: u32 = 1_000;
/// The server tick the script sends `30 Advance` at, ms. Ticks lie on this grid
/// of script time, split at scripted events.
pub const ADVANCE_MS: u32 = 20;
/// Milliseconds an agent stands at each end of its segment.
const PAUSE_MS: u32 = 2_000;
/// The speeds agents are given, cycled: run, walk, run.
const SPEEDS: [f32; 3] = [288.0, 100.0, 288.0];
/// Half the length of each agent's segment, world units.
const HALF_LEG: f32 = 400.0;
/// Spacing between agents' segments, world units.
const SPACING: f32 = 250.0;
/// A scattered home is resampled this many times before giving up.
const SCATTER_TRIES: u32 = 256;
/// The least distance between two scattered homes.
const SCATTER_HOMES_APART: f32 = 24.0;
/// A local player's home is scattered this close to the focus.
const SCATTER_LOCAL_RADIUS: f32 = 150.0;
/// Percent of scattered homes on the view's side of the focus.
const SCATTER_IN_VIEW_PERCENT: u32 = 80;
/// Percent of scattered agents standing still, as an outpost's players do.
const SCATTER_STAND_PERCENT: u32 = 40;
/// A scattered walker's destination, world units from its home.
const SCATTER_WALK: (f32, f32) = (300.0, 1500.0);
/// The latest a scattered walker starts, ms after the first pause.
const SCATTER_START_MS: u32 = 8_000;
/// The agent flags of a player in town.
const TOWN_PLAYER_FLAGS: u32 = 5;
/// Their team token: the four characters `play`.
const PLAY_TEAM_TOKEN: u32 = 0x706c_6179;

/// (`EDEN_AGENTS_SCATTER`): where a scattered crowd stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scatter {
    /// The ground point the camera looks at.
    pub focus: [f32; 2],
    /// The view's direction on the ground (unit).
    pub forward: [f32; 2],
    /// World units around `focus`.
    pub radius: f32,
    /// The stream's seed.
    pub seed: u64,
}

/// `SplitMix64`: the same crowd for the same seed on every machine.
struct ScatterRng(u64);

impl ScatterRng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `0.0..1.0`.
    #[allow(clippy::cast_precision_loss, reason = "a uniform sample")]
    fn unit(&mut self) -> f32 {
        ((self.next() >> 40) as f32) / 16_777_216.0
    }

    /// `0..n`.
    fn below(&mut self, n: u32) -> u32 {
        let below = self.next().checked_rem(u64::from(n.max(1))).unwrap_or(0);
        u32::try_from(below).unwrap_or(0)
    }

    /// A point uniform in the disc of `radius` around `centre`.
    fn in_disc(&mut self, centre: [f32; 2], radius: f32) -> [f32; 2] {
        let r = radius * self.unit().sqrt();
        let a = std::f32::consts::TAU * self.unit();
        [centre[0] + r * a.cos(), centre[1] + r * a.sin()]
    }
}

/// `n` homes around `scatter.focus` where `walkable` holds, about
/// [`SCATTER_IN_VIEW_PERCENT`] on the view's side, at least
/// [`SCATTER_HOMES_APART`] apart. A point off the mesh is resampled, never
/// snapped. The first (`local`: the player, when there is one) is near the
/// focus. A home that cannot be found after [`SCATTER_TRIES`] repeats the
/// last one found, so the list keeps one row per agent.
fn scatter_homes(
    scatter: &Scatter,
    n: usize,
    local: bool,
    rng: &mut ScatterRng,
    walkable: impl Fn(f32, f32) -> bool,
) -> Vec<[f32; 2]> {
    let mut homes: Vec<[f32; 2]> = Vec::with_capacity(n);
    for i in 0..n {
        let near = local && i == 0;
        // The player near the focus, or anywhere if the focus is off the mesh.
        let near_radius = scatter.radius.min(SCATTER_LOCAL_RADIUS);
        let radii = [
            if near { near_radius } else { scatter.radius },
            scatter.radius,
        ];
        let in_view = near || rng.below(100) < SCATTER_IN_VIEW_PERCENT;
        let found = radii.iter().find_map(|&radius| {
            (0..SCATTER_TRIES).find_map(|_| {
                let [x, y] = rng.in_disc(scatter.focus, radius);
                let (dx, dy) = (x - scatter.focus[0], y - scatter.focus[1]);
                let behind = dx * scatter.forward[0] + dy * scatter.forward[1] < 0.0;
                let [x, y] = if in_view && behind {
                    [scatter.focus[0] - dx, scatter.focus[1] - dy]
                } else {
                    [x, y]
                };
                let apart = homes
                    .iter()
                    .all(|h| (h[0] - x).hypot(h[1] - y) >= SCATTER_HOMES_APART);
                (apart && walkable(x, y)).then_some([x, y])
            })
        });
        homes.push(
            found
                .or_else(|| homes.last().copied())
                .unwrap_or(scatter.focus),
        );
    }
    homes
}

/// A walker's own destination `SCATTER_WALK` from `home` where `walkable`
/// holds; `None` when none was found.
fn scatter_destination(
    home: [f32; 2],
    rng: &mut ScatterRng,
    walkable: impl Fn(f32, f32) -> bool,
) -> Option<[f32; 2]> {
    (0..SCATTER_TRIES).find_map(|_| {
        let d = (SCATTER_WALK.1 - SCATTER_WALK.0).mul_add(rng.unit(), SCATTER_WALK.0);
        let a = std::f32::consts::TAU * rng.unit();
        let (x, y) = (home[0] + d * a.cos(), home[1] + d * a.sin());
        walkable(x, y).then_some([x, y])
    })
}
/// Each agent starts this much later in its cycle than the one before, ms.
const STAGGER_MS: u32 = 1_300;
/// The NPC and player tags of an `AGENT_SPAWNED` model id.
const NPC_TAG: u32 = 0x2000_0000;
const PLAYER_TAG: u32 = 0x3000_0000;

/// A synthetic agent's model-id tag: a player's, or an NPC's (a ground item
/// stands among the set as an NPC would).
const fn tag_of(kind: &AgentKind) -> u32 {
    match kind {
        AgentKind::Player { .. } => PLAYER_TAG,
        AgentKind::Npc { .. } | AgentKind::CompositeNpc { .. } | AgentKind::GroundItem(_) => {
            NPC_TAG
        }
    }
}
/// How far inside the nearest cell's sides an off-mesh segment end is moved,
/// world units (Eden's choice: clear of the edge the funnel walks along).
pub const PLACE_INSET: f32 = 1.0;

/// How many walk sends [`SyntheticAgents::walk_sends`] keeps.
const WALK_SENDS_KEPT: usize = 1_024;

/// What the stand-in server walks the player to.
#[derive(Debug, Clone, Copy)]
enum Echo {
    /// A point: a click (`CtoS 62`) or a stop (`CtoS 71`).
    To(MapPoint),
    /// A walk from `from` along `delta` (`CtoS 61`).
    Dir { from: MapPoint, delta: [f32; 2] },
}

/// One scripted move: `UpdateMovePath` to `dest` at `at_ms` into the cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leg {
    at_ms: u32,
    dest: MapPoint,
    /// The plane the leg starts on (the message's field 3).
    plane: u32,
}

/// One scripted agent.
#[derive(Debug, Clone, PartialEq)]
struct Scripted {
    id: u32,
    model_id: u32,
    /// Where it is created, and where each cycle starts and ends.
    home: MapPoint,
    speed: f32,
    /// When its first move is issued, script ms after `START_MS`.
    first_ms: u32,
    /// One cycle: out, a pause, back, a pause, ms. `0` for none.
    cycle_ms: u32,
    /// The cycle's moves, in time order.
    legs: Vec<Leg>,
    /// `Spawn::flags` and `team_token`: [`SyntheticAgents::scattered`]'s
    /// town players; else 0 (no body events).
    flags: u32,
    team_token: u32,
}

/// The synthetic set: its script, its model table, and the world it drives.
#[derive(Debug)]
pub struct SyntheticAgents {
    agents: Vec<Scripted>,
    kinds: AgentKinds,
    world: World,
    /// The map's navmesh, when one was given.
    navmesh: Option<Navmesh>,
    /// The world's local player: the set's first player kind, until
    /// [`SyntheticAgents::set_controlled`] hands the role on.
    player: Option<AgentId>,
    /// The set's first player kind, whoever is controlled now.
    home_player: Option<AgentId>,
    /// How many agents the set was built with (ids `1..=built`); the rest
    /// were stood by a caller.
    built: u32,
    /// The stand-in server's answers to the player's orders still to issue,
    /// in time order ([`SyntheticAgents::order_move`]).
    echo: Vec<(u32, WorldEvent)>,
    /// The keyboard walk ([`SyntheticAgents::set_walk_keys`]).
    walker: Walker,
    keys: WalkKeys,
    camera: Option<[f32; 2]>,
    /// The walk's sends, the first [`WALK_SENDS_KEPT`].
    walk_sends: Vec<WalkSend>,
    /// Script ms since `START_MS`, what the world has been advanced to.
    now_ms: u32,
    /// Seconds not yet a whole millisecond.
    carry: f32,
    refused: u64,
    /// Stall notices the view clock raised (none, while ticks keep coming).
    stalls: u64,
}

impl SyntheticAgents {
    /// One agent per kind, on parallel segments centred on `centre`, walking
    /// along `x`, created and standing at their segments' west ends. No
    /// navmesh: the straight segments (the module docs' fallback).
    #[must_use]
    pub fn around(centre: [f32; 2], kinds: &[AgentKind]) -> Self {
        Self::build(centre, kinds, None)
    }

    /// [`SyntheticAgents::around`] on `navmesh`: the segments' ends placed
    /// on it, each way walked along its path (module docs).
    #[must_use]
    pub fn on_navmesh(centre: [f32; 2], kinds: &[AgentKind], navmesh: Navmesh) -> Self {
        Self::build(centre, kinds, Some(navmesh))
    }

    fn build(centre: [f32; 2], kinds: &[AgentKind], navmesh: Option<Navmesh>) -> Self {
        let mut table = AgentKinds::default();
        let mut agents = Vec::with_capacity(kinds.len());
        let mut player = None;
        let count = kinds.len();
        for ((i, kind), id) in kinds.iter().enumerate().zip(1_u32..) {
            let tag = tag_of(kind);
            // The first player is the local player: it moves when ordered.
            let local = tag == PLAYER_TAG && player.is_none();
            if local {
                player = Some(AgentId(id));
            }
            let model_id = tag | id;
            table.insert(model_id, kind.clone());
            #[allow(
                clippy::cast_precision_loss,
                reason = "a handful of agents; exact in f32"
            )]
            let (row, rows) = (i as f32, count as f32);
            let y = centre[1] + (row - (rows - 1.0) * 0.5) * SPACING;
            let speed = i
                .checked_rem(SPEEDS.len())
                .and_then(|k| SPEEDS.get(k))
                .copied()
                .unwrap_or(288.0);
            let from = MapPoint::new(centre[0] - HALF_LEG, y, 0);
            let to = MapPoint::new(centre[0] + HALF_LEG, y, 0);
            let (home, out, back) = match navmesh.as_ref() {
                None => (from, vec![to], vec![from]),
                Some(nav) => routes_on(nav, from, to),
            };
            let (legs, cycle_ms) = if local || demo_scene::stands(kind) {
                (Vec::new(), 0)
            } else {
                schedule(home, &out, &back, speed)
            };
            agents.push(Scripted {
                id,
                model_id,
                home,
                speed,
                first_ms: PAUSE_MS.saturating_add(STAGGER_MS.saturating_mul(id.saturating_sub(1))),
                cycle_ms,
                legs,
                flags: 0,
                team_token: 0,
            });
        }
        Self::finish(agents, table, navmesh, player, count)
    }

    /// One agent per kind, scattered per [`Scatter`] on
    /// `navmesh`'s walkable ground: each home and destination sampled and
    /// resampled, never snapped; about `SCATTER_STAND_PERCENT` stand, the
    /// rest walk their own routes at their own speeds from their own start.
    /// They spawn as town players (solid, `play`, radius 12), so same-team
    /// players walk through each other as in a real outpost while the body
    /// events run.
    #[must_use]
    pub fn scattered(kinds: &[AgentKind], navmesh: Navmesh, scatter: &Scatter) -> Self {
        let mut table = AgentKinds::default();
        let count = kinds.len();
        let mut rng = ScatterRng(scatter.seed);
        let first_player = kinds.iter().position(|k| tag_of(k) == PLAYER_TAG);
        let map = navmesh.map();
        let walkable = |x: f32, y: f32| path_walkable(map, MapPoint::new(x, y, 0)).is_some();
        let homes = scatter_homes(scatter, count, first_player == Some(0), &mut rng, walkable);
        let mut agents = Vec::with_capacity(count);
        let mut player = None;
        for ((kind, id), &[x, y]) in kinds.iter().zip(1_u32..).zip(&homes) {
            let tag = tag_of(kind);
            let local = tag == PLAYER_TAG && player.is_none();
            if local {
                player = Some(AgentId(id));
            }
            let model_id = tag | id;
            table.insert(model_id, kind.clone());
            let home = MapPoint::new(x, y, 0);
            let speed = SPEEDS
                .get(usize::try_from(rng.below(3)).unwrap_or(0))
                .copied()
                .unwrap_or(288.0);
            let stands =
                local || demo_scene::stands(kind) || rng.below(100) < SCATTER_STAND_PERCENT;
            let destination = if stands {
                None
            } else {
                scatter_destination([x, y], &mut rng, walkable)
            };
            let (legs, cycle_ms) = destination.map_or_else(
                || (Vec::new(), 0),
                |[tx, ty]| {
                    let (_, out, back) = routes_on(&navmesh, home, MapPoint::new(tx, ty, 0));
                    schedule(home, &out, &back, speed)
                },
            );
            agents.push(Scripted {
                id,
                model_id,
                home,
                speed,
                first_ms: PAUSE_MS.saturating_add(rng.below(SCATTER_START_MS)),
                cycle_ms,
                legs,
                flags: TOWN_PLAYER_FLAGS,
                team_token: PLAY_TEAM_TOKEN,
            });
        }
        Self::finish(agents, table, Some(navmesh), player, count)
    }

    /// The set over its scripted `agents`, each spawned at its home.
    fn finish(
        agents: Vec<Scripted>,
        kinds: AgentKinds,
        navmesh: Option<Navmesh>,
        player: Option<AgentId>,
        count: usize,
    ) -> Self {
        let mut set = Self {
            agents,
            kinds,
            world: World::new(Replica::View),
            navmesh,
            player,
            home_player: player,
            built: u32::try_from(count).unwrap_or(u32::MAX),
            echo: Vec::new(),
            walker: Walker::default(),
            keys: WalkKeys::default(),
            camera: None,
            walk_sends: Vec::new(),
            now_ms: 0,
            carry: 0.0,
            refused: 0,
            stalls: 0,
        };
        set.apply(WorldEvent::Connect {
            instance_ms: START_MS,
        });
        let spawns: Vec<WorldEvent> = set.agents.iter().map(|a| a.spawn(START_MS)).collect();
        for event in spawns {
            set.apply(event);
        }
        if let Some(id) = player {
            set.world.set_local_player(id);
        }
        set
    }

    /// One more agent under a caller's `id`, standing (no script) at
    /// `offset` from the local player's home, placed on the navmesh when
    /// there is one, drawn as `kind`. For agents another source names by id:
    /// the offline flow's party, whose bars select by agent id. Nothing is
    /// added, and `false` comes back, without a local player or when `id`
    /// is already in the set.
    pub fn add_standing(&mut self, id: AgentId, kind: AgentKind, offset: [f32; 2]) -> bool {
        let home = self
            .player
            .and_then(|p| self.agents.iter().find(|a| AgentId(a.id) == p))
            .map(|p| p.home);
        let Some(home) = home.filter(|_| !self.contains(id)) else {
            return false;
        };
        self.stand(id, kind, offset_from(home, offset));
        true
    }

    /// Makes standing agent `id` the world's local player (Eden's dev menu,
    /// OURS): the old player's drawn copy goes back to its server copy
    /// (`World::player_stop_client_control`) and stands; the walk starts
    /// afresh on the new one. An agent with a script (a walker) is refused,
    /// as is one not in the set. `true` when `id` is the local player after.
    pub fn set_controlled(&mut self, id: AgentId) -> bool {
        if self.player == Some(id) {
            return true;
        }
        if !self
            .agents
            .iter()
            .any(|a| AgentId(a.id) == id && a.cycle_ms == 0)
        {
            return false;
        }
        self.world.player_stop_client_control();
        self.player = Some(id);
        self.world.set_local_player(id);
        self.walker = Walker::default();
        true
    }

    /// The set's first player kind (the local player it was built with),
    /// whoever is controlled now.
    #[must_use]
    pub const fn home_player(&self) -> Option<AgentId> {
        self.home_player
    }

    /// Whether `id` is one of the set's own agents other than its home
    /// player: the demo scene's models and walkers (the dev menu's "Demo
    /// NPCs"), not an agent a caller stood.
    #[must_use]
    pub fn is_demo(&self, id: AgentId) -> bool {
        (1..=self.built).contains(&id.0) && Some(id) != self.home_player
    }

    /// Whether `id` is in the set.
    #[must_use]
    pub fn contains(&self, id: AgentId) -> bool {
        self.agents.iter().any(|a| AgentId(a.id) == id)
    }

    /// One more standing agent, `kind` under `id`, at `want` (placed on the
    /// navmesh when there is one).
    fn stand(&mut self, id: AgentId, kind: AgentKind, want: MapPoint) {
        let tag = tag_of(&kind);
        let model_id = tag | id.0;
        self.kinds.insert(model_id, kind);
        let at = self
            .navmesh
            .as_ref()
            .and_then(|nav| place(nav.map(), want))
            .unwrap_or(want);
        let agent = Scripted {
            id: id.0,
            model_id,
            home: at,
            speed: SPEEDS.first().copied().unwrap_or(288.0),
            first_ms: 0,
            cycle_ms: 0,
            legs: Vec::new(),
            flags: 0,
            team_token: 0,
        };
        let spawn = agent.spawn(START_MS.saturating_add(self.now_ms));
        self.agents.push(agent);
        self.apply(spawn);
    }

    /// The world's local player: the set's first [`AgentKind::Player`] (or
    /// the agent [`SyntheticAgents::set_controlled`] handed the role to),
    /// which stands until ordered ([`SyntheticAgents::order_move`]). `None`
    /// when the set has no player.
    #[must_use]
    pub const fn local_player(&self) -> Option<AgentId> {
        self.player
    }

    /// The world's counters: body stops, assertion refusals.
    #[must_use]
    pub const fn world_stats(&self) -> crate::world::WorldStats {
        self.world.stats()
    }

    /// Every scripted agent drawn as an [`AgentKind::Player`].
    #[must_use]
    pub fn players(&self) -> Vec<AgentId> {
        self.agents
            .iter()
            .filter(|a| matches!(self.kinds.get(a.model_id), Some(AgentKind::Player { .. })))
            .map(|a| AgentId(a.id))
            .collect()
    }

    /// The player's first-person set `(on)` on the set's world.
    pub fn set_first_person(&mut self, on: bool) {
        self.world.set_first_person(on);
    }

    /// A walk click: the world's move-position order
    /// ([`World::order_move`]) over the set's navmesh (else the straight
    /// line). When the order is sent, the set **stands in for the server**
    /// — Eden's mock, not client behaviour: from the server copy's point at
    /// the next tick it walks the player along its own path-search path to
    /// `target` (else straight at it), one `UpdateMovePath` per leg, so the
    /// server copy follows the prediction and the tracker keeps it. A newer
    /// order replaces the answer to an older one.
    ///
    /// # Errors
    ///
    /// As [`World::order_move`].
    pub fn order_move(&mut self, target: MapPoint) -> Result<OrderMove, WorldError> {
        let order = match self.navmesh.as_ref() {
            Some(nav) => self.world.order_move(target, &nav.query()),
            None => self.world.order_move(target, &StraightLine),
        }?;
        if order.send.is_some() {
            self.echo_order(Echo::To(target));
        }
        Ok(order)
    }

    /// A ground click's walk, the client's walk-to-point. It clears the autorun
    /// word, runs a zero-time walk advance so the key change sends its stop
    /// (`CtoS 71`) **before** the order, then the move-position order
    /// ([`Self::order_move`]). A stop sent after the order (the autorun's end
    /// seen on the next frame) would stop the click's walk.
    ///
    /// # Errors
    ///
    /// As [`World::order_move`].
    pub fn walk_to_point(&mut self, target: MapPoint) -> Result<OrderMove, WorldError> {
        self.keys.autorun = false;
        // The walk-to-point takes the keys' control before its
        // zero-time advance, so that frame sends nothing.
        self.walker.drop_own_control();
        self.walk(0.0);
        self.order_move(target)
    }

    /// The keys the local player holds from now on, and the camera's forward
    /// vector for the walk's first frame (the camera vector).
    /// Each [`SyntheticAgents::step`] runs the walk controller once
    /// ([`crate::walk::Walker`]); its sends are answered by the stand-in
    /// server as an order's are: `CtoS 61` by walking the server copy along
    /// its own walk-and-slide from the point sent, `CtoS 71` by walking it to
    /// the stop point. `CtoS 64` (turning in place) gets no answer.
    pub fn set_walk_keys(&mut self, keys: WalkKeys, camera: Option<[f32; 2]>) {
        self.keys = keys;
        self.camera = camera;
    }

    /// A left press on the game view that reached the walk's mouse down (no
    /// agent took it), now on the set's clock: the click-hold steering
    /// times from it ([`Walker::on_mouse_down`]).
    pub fn mouse_down(&mut self) {
        self.walker
            .on_mouse_down(START_MS.saturating_add(self.now_ms));
    }

    /// Where the pointer's ray meets the map, for the click-hold steering
    /// ([`Walker::set_pointer_ground`]).
    pub const fn set_pointer_ground(&mut self, ground: Option<[f32; 2]>) {
        self.walker.set_pointer_ground(ground);
    }

    /// The local player's drawn facing (the direction of the copy the walk
    /// reads): the vector the viewer seeds the walk with while its camera is
    /// not the client's follow camera. `None` without a player.
    #[must_use]
    pub fn player_facing(&self) -> Option<[f32; 2]> {
        self.world.motion(self.player?).map(|m| m.direction)
    }

    /// The keyboard walk's controller: the player's desired direction and
    /// the walk state the follow camera reads (`crate::walk::camera`).
    pub const fn walker_mut(&mut self) -> &mut Walker {
        &mut self.walker
    }

    /// What the walk controller sent so far, oldest first (the viewer's
    /// diagnostics; nothing leaves the process).
    #[must_use]
    pub fn walk_sends(&self) -> &[WalkSend] {
        &self.walk_sends
    }

    /// One frame of the walk controller (module docs of [`crate::walk`]).
    fn walk(&mut self, dt: f32) {
        let now = START_MS.saturating_add(self.now_ms);
        let sent = match self.navmesh.as_ref() {
            Some(nav) => self.walker.advance(
                &mut self.world,
                self.keys,
                dt,
                now,
                self.camera,
                &nav.query(),
            ),
            None => self.walker.advance(
                &mut self.world,
                self.keys,
                dt,
                now,
                self.camera,
                &StraightLine,
            ),
        };
        let Ok(sent) = sent else {
            self.refused = self.refused.saturating_add(1);
            return;
        };
        for send in sent {
            match send {
                WalkSend::MoveDir(order) => self.echo_order(Echo::Dir {
                    from: order.point,
                    delta: order.delta,
                }),
                WalkSend::Stop(stop) => self.echo_order(Echo::To(stop.point)),
                // No answer: the drawn copy turns on its own (the rotate).
                WalkSend::Rotate(_) => {}
            }
            if self.walk_sends.len() < WALK_SENDS_KEPT {
                self.walk_sends.push(send);
            }
        }
    }

    /// The stand-in server's answer to an order (see
    /// [`SyntheticAgents::order_move`]).
    fn echo_order(&mut self, order: Echo) {
        let Some(id) = self.player else {
            return;
        };
        self.echo.clear();
        let start = self
            .now_ms
            .checked_div(ADVANCE_MS)
            .unwrap_or(0)
            .saturating_add(1)
            .saturating_mul(ADVANCE_MS);
        let server_at = START_MS.saturating_add(start);
        let (Some(motion), Some(agent)) = (
            self.world.server_motion(id),
            self.agents.iter().find(|a| AgentId(a.id) == id),
        ) else {
            return;
        };
        let here = motion.point_or_leg_end(server_at, None);
        let way = match (order, self.navmesh.as_ref()) {
            (Echo::To(target), Some(nav)) => path(nav, here, target),
            (Echo::To(target), None) => vec![target],
            (Echo::Dir { from, delta }, Some(nav)) => {
                nav.query().path_along(from, delta, DIRECTION_MAX_POINTS)
            }
            (Echo::Dir { from, delta }, None) => {
                vec![MapPoint::new(
                    from.x + delta[0],
                    from.y + delta[1],
                    from.plane,
                )]
            }
        };
        let (legs, _) = schedule(here, &way, &[], agent.speed);
        self.echo = legs
            .into_iter()
            .map(|leg| {
                (
                    start.saturating_add(leg.at_ms),
                    WorldEvent::UpdateMovePath {
                        agent: id,
                        dest: leg.dest,
                        plane: leg.plane,
                    },
                )
            })
            .collect();
    }

    /// How many agents.
    #[must_use]
    pub fn len(&self) -> usize {
        self.agents.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// Tagged model id to model, for [`super::frames_from`].
    #[must_use]
    pub const fn kinds(&self) -> &AgentKinds {
        &self.kinds
    }

    /// The kinds to equip: a viewer's wields and linked items
    /// ([`AgentKinds::set_wield`], [`AgentKinds::set_links`]).
    pub const fn kinds_mut(&mut self) -> &mut AgentKinds {
        &mut self.kinds
    }

    /// The navmesh the set walks on, if it was given one.
    #[must_use]
    pub const fn navmesh(&self) -> Option<&Navmesh> {
        self.navmesh.as_ref()
    }

    /// Script seconds so far.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a viewer session's milliseconds; f32 is exact to 2^24 ms"
        )]
        let ms = self.now_ms as f32;
        ms / 1_000.0
    }

    /// Events the world refused (none, for a correct script).
    #[must_use]
    pub const fn refused(&self) -> u64 {
        self.refused
    }

    /// Stall notices the view clock raised (`CtoS 12`/`13`; none for a
    /// script that keeps ticking).
    #[must_use]
    pub const fn stalls(&self) -> u64 {
        self.stalls
    }

    /// Advances the world `dt` seconds of frame time, issuing each scripted
    /// move at its own millisecond. The walk controller runs first, once, as
    /// the client's walk advance runs before the agents advance;
    /// with keys held, the result depends on how the caller slices its
    /// frames, as the client's does.
    pub fn step(&mut self, dt: f32) {
        self.walk(dt.max(0.0));
        let total = self.carry + dt.max(0.0) * 1_000.0;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "non-negative and far below u32::MAX per frame"
        )]
        let whole = total.floor() as u32;
        self.carry = total - total.floor();
        let end = self.now_ms.saturating_add(whole);
        let mut due: Vec<(u32, WorldEvent)> = self
            .agents
            .iter()
            .flat_map(|agent| agent.moves_in(self.now_ms, end))
            .collect();
        let answered = self.echo.partition_point(|&(at, _)| at <= end);
        due.extend(self.echo.drain(..answered));
        due.sort_by_key(|(at, _)| *at);
        for (at, event) in due {
            self.advance_to(at);
            self.apply(event);
        }
        self.advance_to(end);
    }

    /// The world's picture now, standing on `ground`.
    #[must_use]
    pub fn snapshot(&self, ground: &dyn crate::world::Altitude) -> WorldSnapshot {
        self.world.snapshot(ground)
    }

    /// Server ticks up to `at`: each an `Advance`, then the same frame time
    /// on the view (module docs). Tick ends lie on the [`ADVANCE_MS`] grid.
    fn advance_to(&mut self, at: u32) {
        while self.now_ms < at {
            let next_tick = self
                .now_ms
                .saturating_add(ADVANCE_MS)
                .checked_div(ADVANCE_MS)
                .map_or(at, |n| n.saturating_mul(ADVANCE_MS));
            let end = next_tick.min(at);
            let delta = end.saturating_sub(self.now_ms);
            self.now_ms = end;
            self.apply(WorldEvent::Advance { delta_ms: delta });
            self.view_frame(delta);
        }
    }

    /// One frame of the drawn copies, on the set's navmesh.
    fn view_frame(&mut self, delta_ms: u32) {
        match advance_view_on(&mut self.world, self.navmesh.as_ref(), delta_ms) {
            Ok(None) => {}
            Ok(Some(_)) => self.stalls = self.stalls.saturating_add(1),
            Err(_) => self.refused = self.refused.saturating_add(1),
        }
    }

    fn apply(&mut self, event: WorldEvent) {
        let result: Result<(), WorldError> =
            apply_on(&mut self.world, self.navmesh.as_ref(), event);
        if result.is_err() {
            self.refused = self.refused.saturating_add(1);
        }
    }
}

/// `at` moved by `offset`, on `at`'s plane.
fn offset_from(at: MapPoint, offset: [f32; 2]) -> MapPoint {
    MapPoint::new(at.x + offset[0], at.y + offset[1], at.plane)
}

/// On `nav`: home (`from` placed on the mesh), the way out to `to` (placed),
/// and the way back. An end with no walkable cell, or no path, leaves both
/// ways empty: the agent stands.
fn routes_on(
    nav: &Navmesh,
    from: MapPoint,
    to: MapPoint,
) -> (MapPoint, Vec<MapPoint>, Vec<MapPoint>) {
    let map = nav.map();
    let Some(home) = place(map, from) else {
        return (from, Vec::new(), Vec::new());
    };
    let Some(target) = place(map, to) else {
        return (home, Vec::new(), Vec::new());
    };
    let out = path(nav, home, target);
    let Some(&end) = out.last() else {
        return (home, out, Vec::new());
    };
    let mut back = path(nav, end, home);
    #[allow(clippy::float_cmp, reason = "home is the search's exact destination")]
    let at_home = back.last().is_some_and(|p| p.x == home.x && p.y == home.y);
    if !at_home {
        // The way out, reversed: the same straight runs.
        back = out.iter().rev().skip(1).copied().chain([home]).collect();
    }
    (home, out, back)
}

/// The map-level path search `(from, to)` under the movement budget: its points, empty for
/// no path. A partial path or the fallback walk ends short of `to`, on the
/// mesh.
fn path(nav: &Navmesh, from: MapPoint, to: MapPoint) -> Vec<MapPoint> {
    match path_to_point(nav.map(), nav.blocked(), from, to, SearchLimits::MOVEMENT) {
        PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => {
            w.into_iter().map(|w| w.point).collect()
        }
        PathOutcome::NoPath(_) => Vec::new(),
    }
}

/// `p` if it is walkable; else a walkable point of the nearest cell (any
/// plane, the lowest id on a tie): `p` moved inside it, else its centre.
fn place(map: &PathMap, p: MapPoint) -> Option<MapPoint> {
    if path_walkable(map, p).is_some() {
        return Some(p);
    }
    let mut nearest: Option<(f32, u32, &Trapezoid)> = None;
    for id in 0..map.trapezoid_count() {
        let Some((plane, t)) = map.trapezoid(TrapId(id)) else {
            continue;
        };
        let d = dist_to_trapezoid_sq(p.x, p.y, t);
        if nearest.is_none_or(|(best, _, _)| d < best) {
            nearest = Some((d, plane, t));
        }
    }
    let (_, plane, t) = nearest?;
    [inside(p, t), centre(t)]
        .into_iter()
        .map(|[x, y]| MapPoint::new(x, y, plane))
        .find(|&q| path_walkable(map, q).is_some())
}

/// `p` clamped into `t`, [`PLACE_INSET`] inside each side the cell is wide
/// enough for (else its middle on that axis).
fn inside(p: MapPoint, t: &Trapezoid) -> [f32; 2] {
    let into = |v: f32, lo: f32, hi: f32| {
        if hi - lo > 2.0 * PLACE_INSET {
            v.max(lo + PLACE_INSET).min(hi - PLACE_INSET)
        } else {
            f32::midpoint(lo, hi)
        }
    };
    let (yb, yt) = (t.y_bottom, t.y_top);
    let y = into(p.y, yb, yt);
    let k = if yt > yb { (y - yb) / (yt - yb) } else { 0.5 };
    let xl = (t.x_top_left - t.x_bottom_left).mul_add(k, t.x_bottom_left);
    let xr = (t.x_top_right - t.x_bottom_right).mul_add(k, t.x_bottom_right);
    [into(p.x, xl, xr), y]
}

/// The midpoint of `t`'s mid-height segment.
fn centre(t: &Trapezoid) -> [f32; 2] {
    let xl = f32::midpoint(t.x_top_left, t.x_bottom_left);
    let xr = f32::midpoint(t.x_top_right, t.x_bottom_right);
    [f32::midpoint(xl, xr), f32::midpoint(t.y_top, t.y_bottom)]
}

/// One cycle from `home`: a leg to each point of `out` (each issued when the
/// last arrives), a pause, the same along `back`, a pause. Zero-length legs
/// are dropped; no legs is a cycle of `0`.
fn schedule(home: MapPoint, out: &[MapPoint], back: &[MapPoint], speed: f32) -> (Vec<Leg>, u32) {
    let mut legs = Vec::with_capacity(out.len().saturating_add(back.len()));
    let (mut t, mut at) = (0_u32, home);
    for way in [out, back] {
        for &dest in way {
            let len = (dest.x - at.x).hypot(dest.y - at.y);
            if len.is_nan() || len <= 0.0 {
                continue;
            }
            legs.push(Leg {
                at_ms: t,
                dest,
                plane: at.plane,
            });
            t = t.saturating_add(leg_ms(len, speed));
            at = dest;
        }
        t = t.saturating_add(PAUSE_MS);
    }
    let cycle = if legs.is_empty() { 0 } else { t };
    (legs, cycle)
}

/// `distance / speed` in whole ms.
fn leg_ms(distance: f32, speed: f32) -> u32 {
    if speed <= 0.0 {
        return 0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few seconds, positive"
    )]
    let ms = (distance / speed * 1_000.0).ceil() as u32;
    ms
}

impl Scripted {
    /// `Create` at script time `time` (ms, `START_MS` for the set's own).
    fn spawn(&self, time: u32) -> WorldEvent {
        let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
        WorldEvent::Create(Spawn {
            agent: AgentId(self.id),
            model_id: self.model_id,
            kind: crate::world::AgentKind::from_wire(1),
            flags: self.flags,
            point: self.home,
            direction: [1.0, 0.0],
            facing: 1,
            max_speed: self.speed,
            move_speed: 1.0,
            radius: 12.0,
            team_token: self.team_token,
            team_radius: 0.0,
            stop_movement: 0,
            stop_rotation: 0,
            time,
            path_around_count: 0,
            velocity: [0.0, 0.0],
            target: nowhere,
            move_target: 0,
            segment: nowhere,
        })
    }

    /// The moves issued in `(from, to]` script ms: cycle `c`'s legs at
    /// `first + c * cycle + leg.at_ms`.
    fn moves_in(&self, from: u32, to: u32) -> Vec<(u32, WorldEvent)> {
        let mut out = Vec::new();
        if self.cycle_ms == 0 {
            return out;
        }
        let mut c = from
            .saturating_sub(self.first_ms)
            .checked_div(self.cycle_ms)
            .unwrap_or(0);
        loop {
            let start = self
                .first_ms
                .saturating_add(c.saturating_mul(self.cycle_ms));
            if start > to || start == u32::MAX {
                break;
            }
            for leg in &self.legs {
                let at = start.saturating_add(leg.at_ms);
                if at > to || at == u32::MAX {
                    break;
                }
                if at > from || (from == 0 && at == 0) {
                    out.push((
                        at,
                        WorldEvent::UpdateMovePath {
                            agent: AgentId(self.id),
                            dest: leg.dest,
                            plane: leg.plane,
                        },
                    ));
                }
            }
            c = c.saturating_add(1);
        }
        out
    }
}

pub mod demo_scene;

#[cfg(test)]
mod navmesh_tests;

#[cfg(test)]
mod order_tests;

#[cfg(test)]
mod turn_tests;

#[cfg(test)]
mod slide_tests;

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::expect_used,
    reason = "exact literals: script positions are exact at these times"
)]
mod tests {
    use super::{
        AgentKind, HALF_LEG, PAUSE_MS, SCATTER_HOMES_APART, Scatter, ScatterRng, SyntheticAgents,
        scatter_homes, schedule,
    };
    use crate::world::{AgentId, NoGround};
    use eden_pathing::MapPoint;

    fn npc(id: u32) -> AgentKind {
        AgentKind::Npc { model_file_id: id }
    }

    /// The same seed gives the same homes; each is walkable
    /// and apart from the others; most lie on the view's side of the focus
    /// and some behind it. **Fails if** a point off the mesh is kept, two
    /// homes coincide, the stream depends on anything but the seed, or the
    /// view's side is not favoured.
    #[test]
    fn scattered_homes_are_walkable_distinct_and_seeded() {
        let scatter = Scatter {
            focus: [100.0, -50.0],
            forward: [1.0, 0.0],
            radius: 1500.0,
            seed: 37,
        };
        // A mesh with a strip missing: `0 <= x < 120` is off it.
        let walkable = |x: f32, _y: f32| !(0.0..120.0).contains(&x);
        let homes = |seed: u64| scatter_homes(&scatter, 100, true, &mut ScatterRng(seed), walkable);
        let first = homes(37);
        assert_eq!(first, homes(37), "the same seed");
        assert_ne!(first, homes(38), "another seed");
        assert_eq!(first.len(), 100);
        for (i, a) in first.iter().enumerate() {
            assert!(walkable(a[0], a[1]), "{a:?} is off the mesh");
            assert!(
                (a[0] - 100.0).hypot(a[1] + 50.0) <= 1500.5,
                "{a:?} is outside the radius"
            );
            for b in first.iter().skip(i + 1) {
                assert!(
                    (a[0] - b[0]).hypot(a[1] - b[1]) >= SCATTER_HOMES_APART,
                    "{a:?} and {b:?} coincide"
                );
            }
        }
        let ahead = first.iter().filter(|h| h[0] >= 100.0).count();
        assert!(
            (60..100).contains(&ahead),
            "{ahead} of 100 on the view's side"
        );
        // The focus and its surroundings off the mesh: the player still gets
        // walkable ground rather than being left on the focus with no path.
        let hole = |x: f32, y: f32| (x - 100.0).hypot(y + 50.0) >= 400.0;
        let far = scatter_homes(&scatter, 3, true, &mut ScatterRng(37), hole);
        assert!(far.iter().all(|h| hole(h[0], h[1])), "{far:?}");
    }

    /// A repeated waypoint is no leg: a path with a duplicate
    /// gives one leg per distinct point, timed by distance, and a cycle with
    /// no leg at all is `0`.
    ///
    /// Fails when the zero-length guard is removed (a leg to the same point).
    #[test]
    fn a_zero_length_leg_is_dropped() {
        let home = MapPoint::new(0.0, 0.0, 0);
        let a = MapPoint::new(288.0, 0.0, 0);
        let (legs, cycle) = schedule(home, &[a, a], &[home, home], 288.0);
        assert_eq!(legs.len(), 2, "{legs:?}");
        assert_eq!(legs[1].at_ms, 1_000 + PAUSE_MS);
        assert_eq!(cycle, 2 * (1_000 + PAUSE_MS));
        assert_eq!(schedule(home, &[home], &[], 288.0), (Vec::new(), 0));
    }

    /// Stand, run out, stand, run back -- through the world model: the row's
    /// position, velocity, facing and movement state agree at each phase, and
    /// the script refuses nothing.
    #[test]
    fn the_script_drives_the_world_out_and_back() {
        let mut set = SyntheticAgents::around([0.0, 0.0], &[npc(1)]);
        let row = |set: &SyntheticAgents| {
            *set.snapshot(&NoGround)
                .agent(AgentId(1))
                .expect("agent 1 exists")
        };
        set.step(0.5);
        let still = row(&set);
        assert_eq!(still.point.x, -HALF_LEG);
        assert!(!still.moving && still.movement_animation.is_none());

        // Half-way along the eastbound leg: 2 s pause + 800/288/2 s.
        let leg = 2.0 * HALF_LEG / 288.0;
        set.step(1.5 + leg * 0.5);
        let out = row(&set);
        assert!(out.point.x.abs() < 5.0, "{out:?}");
        assert!(out.moving && out.velocity[0] > 0.0);
        assert_eq!(out.movement_animation, Some(24), "288 is the middle band");
        assert!(out.direction[0] > 0.99);

        // Past the east end's pause and half-way back.
        #[allow(clippy::cast_precision_loss, reason = "2000 ms, exact")]
        let pause = PAUSE_MS as f32 / 1_000.0;
        set.step(leg * 0.5 + pause + leg * 0.5);
        let back = row(&set);
        assert!(back.point.x.abs() < 5.0, "{back:?}");
        assert!(back.velocity[0] < 0.0 && back.direction[0] < -0.99);
        assert_eq!(set.refused(), 0);
        assert_eq!(set.stalls(), 0, "the ticks keep the view clock running");
    }

    /// The walker's speed lands in the slow band; the model table maps the
    /// tagged ids back to the kinds given.
    #[test]
    fn a_walker_selects_the_slow_band_and_ids_map_back() {
        let kinds = [npc(10), npc(20)];
        let mut set = SyntheticAgents::around([0.0, 0.0], &kinds);
        set.step(4.0);
        let walker = *set
            .snapshot(&NoGround)
            .agent(AgentId(2))
            .expect("agent 2 exists");
        assert_eq!(walker.movement_animation, Some(17), "100 u/s is slow");
        assert_eq!(set.kinds().get(walker.model_id), Some(&kinds[1]));
        assert_eq!(walker.model_id >> 28, 2, "an NPC tag");
    }

    /// Stepping in many small frames reaches the same world as one big step.
    #[test]
    fn the_script_is_a_function_of_time() {
        let kinds = [npc(1), npc(2), npc(3)];
        let mut once = SyntheticAgents::around([0.0, 0.0], &kinds);
        once.step(7.25);
        let mut often = SyntheticAgents::around([0.0, 0.0], &kinds);
        for _ in 0..29 {
            often.step(0.25);
        }
        let (a, b) = (once.snapshot(&NoGround), often.snapshot(&NoGround));
        assert_eq!(a, b);
        assert_eq!(a.time_ms, 1_000 + 7_250, "the view clock is the script's");
        assert_eq!(once.stalls() + often.stalls(), 0);
    }
}
