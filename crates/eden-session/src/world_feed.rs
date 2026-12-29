//! The drawn world (`eden_client::world`, `Replica::View`) the game link's
//! [`WorldEvent`]s build, advanced once per frame of the flow's worker.
//!
//! **Where it lives, and why there.** The world viewer is a second process
//! (`ui_flow`'s module docs) and the game link is this one's, so the world
//! is kept beside the link, on the flow's worker: its "frame" is one worker
//! pass — until the viewer draws the instance, which then runs the drawn
//! copies' clock on its own frames (`SessionWorld::viewer_frame`, the
//! client's per-frame agent advance once per drawn frame) and the worker's pass only
//! collects its notices. `World::advance_view` answers with the client's stall notice
//! (`CtoS 12` after 1250 ms with no `Advance`, `13` when one comes back;
//! the tracker's elapsed-time adjustment) and the worker sends it on the
//! game link through the flow — **the only sender**; no link sends one on a
//! timer of its own.
//!
//! **The navmesh.** Entering a map ([`WorldFeed::enter_map`]) loads its
//! `Path` chunk (`eden_client::map_content::path`) and the world's queries — the
//! playback's 25-unit snap, a controlled agent's corrections — ask it
//! (`eden_client::map_content::path::{apply_on, advance_view_on}`, the one copy of
//! that choice, tested there). Maps come from Eden's container with
//! the archive behind it, either alone ([`WorldFeed::reading_maps`]; the file
//! service is never used), opened on the first map.
//! **No navmesh — no game data, or a map without a usable `Path` chunk — is the
//! straight line**, as before a map was available; the reason is logged.
//! Its blocked planes are re-read from the session's kept `273 PropState`
//! records before each message and frame (`SessionWorld::sync_navmesh`).
//! The adapter keeps a pass's `273`s before the pass's world messages apply,
//! where the client takes them in wire order.

use std::path::PathBuf;
use std::time::Instant;

use eden_client::map_content::geometry::MapLoader;
use eden_client::map_content::path::apply_on;
use eden_client::session::flow::MapEntry;
#[cfg(any(test, feature = "test-support"))]
use eden_client::world::{NoGround, WorldSnapshot};
use eden_client::world::{StallNotice, WorldEvent};
use eden_pathing::navmesh::Navmesh;

use crate::session_world::SessionWorld;

/// One instance's drawn world and its frame clock. The world itself is the
/// [`SessionWorld`] the viewer draws ([`Self::sharing`]).
#[derive(Debug)]
pub struct WorldFeed {
    pub world: SessionWorld,
    last_frame: Option<Instant>,
    /// The map entered and when, until its first agent is applied.
    entered: Option<(u32, Instant)>,
    /// The instance's navmesh, if its map has one.
    navmesh: Option<Navmesh>,
    /// Where navmeshes are read from: the container, then the archive
    /// inside if any; `None` reads none.
    #[allow(
        clippy::option_option,
        reason = "outer None reads no map; inner None reads the container without a Gw.dat"
    )]
    dat: Option<Option<PathBuf>>,
    /// `dat`, once opened.
    maps: Option<MapLoader>,
}

impl Default for WorldFeed {
    /// A feed that reads no map: the straight line in every query.
    fn default() -> Self {
        Self::reading(None)
    }
}

impl WorldFeed {
    /// A feed that reads each entered map's navmesh from Eden's container,
    /// then the archive (`eden_base::profile::game_dat`: `EDEN_GAME_DAT`,
    /// else the setting).
    pub fn reading_maps() -> Self {
        Self::reading(Some(eden_base::profile::game_dat()))
    }

    #[allow(
        clippy::option_option,
        reason = "the `dat` field's two levels, see there"
    )]
    fn reading(dat: Option<Option<PathBuf>>) -> Self {
        Self {
            world: SessionWorld::default(),
            last_frame: None,
            entered: None,
            navmesh: None,
            dat,
            maps: None,
        }
    }

    /// This feed building `world` (the host's, shared with the viewer).
    #[must_use]
    pub fn sharing(mut self, world: SessionWorld) -> Self {
        self.world = world;
        self
    }

    /// A new instance on `entry`'s map: an empty world, no frame yet, and
    /// the map's navmesh (else the straight line, the reason logged). The
    /// server's messages and the map's load wait for it: the log says how long.
    pub fn enter_map(&mut self, entry: MapEntry) {
        let file_id = entry.map_file_id;
        let began = Instant::now();
        self.entered = Some((file_id, began));
        self.world.enter(entry);
        self.last_frame = None;
        self.navmesh = self.navmesh_of(file_id);
        eden_base::load_clock::report_since(
            &format!("map {file_id}: entered, its navmesh read"),
            began,
        );
    }

    fn navmesh_of(&mut self, file_id: u32) -> Option<Navmesh> {
        let Some(dat) = self.dat.as_ref() else {
            tracing::info!(file_id, "world: no map archive; the straight line");
            return None;
        };
        if self.maps.is_none() {
            let began = Instant::now();
            match MapLoader::open_container_then_legacy(None, dat.as_deref()) {
                Ok(loader) => {
                    self.maps = Some(loader);
                    eden_base::load_clock::report_since("world: the map archive opened", began);
                }
                Err(error) => {
                    tracing::info!(file_id, %error, "world: the map archive will not open; the straight line");
                    // Not retried for every map: one failure is the archive's.
                    self.dat = None;
                    return None;
                }
            }
        }
        let maps = self.maps.as_ref()?;
        match maps.path_map(file_id) {
            // Its prop tags: the planes `273` closes (`SessionWorld::sync_navmesh`).
            Ok(map) => Some(Navmesh::new(map).with_prop_tags(maps.prop_tags(file_id))),
            Err(error) => {
                tracing::info!(file_id, %error, "world: no navmesh; the straight line");
                None
            }
        }
    }

    /// The navmesh's blocked planes as the kept `273` records leave them.
    fn sync_navmesh(&mut self) {
        if let Some(navmesh) = self.navmesh.as_mut() {
            self.world.sync_navmesh(navmesh);
        }
    }

    /// Whether the instance has a navmesh.
    #[cfg(test)]
    pub const fn has_navmesh(&self) -> bool {
        self.navmesh.is_some()
    }

    /// One message. A refusal is counted by the world (`World::stats`) and
    /// the stream carries on, as the world's own docs ask.
    pub fn apply(&mut self, event: WorldEvent) {
        self.sync_navmesh();
        let agent = matches!(event, WorldEvent::Create(_));
        let navmesh = self.navmesh.as_ref();
        if let Some(Err(error)) = self.world.with_world(|w| apply_on(w, navmesh, event)) {
            tracing::debug!(%error, "world: a game message was refused");
        }
        if agent && let Some((file_id, began)) = self.entered.take() {
            let what = format!("map {file_id}: entered, its first agent applied");
            eden_base::load_clock::report_since(&what, began);
        }
    }

    /// One frame at `now`: the view clock advances by the time since the
    /// last frame (none on the first), and the stall notice it answers with,
    /// if any, is returned for the caller to send.
    pub fn frame(&mut self, now: Instant) -> Option<StallNotice> {
        let elapsed = self
            .last_frame
            .map_or(0, |last| now.saturating_duration_since(last).as_millis());
        self.last_frame = Some(now);
        // The client requires a non-negative `int`; a longer gap is clamped.
        let elapsed = u32::try_from(elapsed.min(i32::MAX as u128)).unwrap_or(0);
        // The viewer runs the clock once it draws the instance
        // (`SessionWorld::worker_frame`).
        self.sync_navmesh();
        match self.world.worker_frame(elapsed, self.navmesh.as_ref())? {
            Ok(notice) => notice,
            Err(error) => {
                tracing::debug!(%error, "world: a frame was refused");
                None
            }
        }
    }

    /// The viewer's movement orders since the last call, for the link.
    pub fn take_moves(&self) -> Vec<eden_client::session::flow::MoveCommand> {
        self.world.take_moves()
    }

    /// The agents as they stand now (no ground: the height is the map
    /// viewer's, [`SessionWorld::snapshot`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn snapshot(&self) -> WorldSnapshot {
        self.world
            .snapshot(&NoGround)
            .map_or_default(|frame| frame.snapshot)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use eden_client::session::flow::MapEntry;
    use eden_client::world::{AgentId, AgentKind, Spawn, StallNotice, WorldEvent};
    use eden_pathing::MapPoint;

    use super::WorldFeed;

    /// The straight distances the wall test's two points may stand apart, the
    /// directions tried, and the playback's snap range the path must exceed
    /// (`world::PLAYBACK_SNAP`).
    const GAPS: [f32; 5] = [6.0, 10.0, 15.0, 20.0, 24.0];
    const DIRECTIONS: u8 = 16;
    const SNAP_RANGE: f32 = 25.0;

    /// Turns the retail test's skip into a failure.
    const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

    /// The demo flow's map (`ui_flow::DEFAULT_MAP`).
    const DEMO_MAP: MapEntry = MapEntry {
        map_file_id: 214_476,
        spawn: [-8329.79, 14504.88],
        plane: 0,
    };

    /// The tests' agent.
    const AGENT: AgentId = AgentId(9);

    /// [`AGENT`] standing at `point`.
    fn spawn_at(point: MapPoint) -> Spawn {
        let nowhere = MapPoint::new(f32::INFINITY, f32::INFINITY, 0);
        Spawn {
            agent: AGENT,
            model_id: 0x2000_0009,
            kind: AgentKind::from_wire(1),
            flags: 0,
            point,
            direction: [1.0, 0.0],
            facing: 1,
            max_speed: 288.0,
            move_speed: 1.0,
            radius: 12.0,
            team_token: 0,
            team_radius: 0.0,
            stop_movement: 0,
            stop_rotation: 0,
            time: 1000,
            path_around_count: 0,
            velocity: [0.0, 0.0],
            target: nowhere,
            move_target: 0,
            segment: nowhere,
        }
    }

    fn at(start: Instant, ms: u64) -> Instant {
        start
            .checked_add(Duration::from_millis(ms))
            .expect("representable")
    }

    /// No `Advance` for 1250 ms of frames draws `Stalled` once; the next
    /// `Advance` draws `Resumed` on the following frame.
    #[test]
    fn a_silent_server_draws_stalled_then_an_advance_resumed() {
        let start = Instant::now();
        let mut feed = WorldFeed::default();
        feed.apply(WorldEvent::Connect { instance_ms: 1000 });
        let mut notices = Vec::new();
        for frame in 0..=100 {
            notices.extend(feed.frame(at(start, frame * 16)));
        }
        assert_eq!(notices, [StallNotice::Stalled]);
        feed.apply(WorldEvent::Advance { delta_ms: 100 });
        let resumed = (101..110).find_map(|frame| feed.frame(at(start, frame * 16)));
        assert_eq!(resumed, Some(StallNotice::Resumed));
    }

    /// A refused message leaves the feed running and the world unchanged.
    #[test]
    fn a_refused_message_is_counted_and_the_feed_carries_on() {
        let start = Instant::now();
        let mut feed = WorldFeed::default();
        feed.apply(WorldEvent::Connect { instance_ms: 0 });
        feed.apply(WorldEvent::Destroy { agent: AgentId(9) });
        assert_eq!(feed.frame(start), None);
        assert_eq!(feed.snapshot().agents, []);
        feed.enter_map(DEMO_MAP);
        assert_eq!(feed.snapshot().agents, []);
        assert!(!feed.has_navmesh(), "the default feed reads no map");
    }

    /// The log's time to a map's first agent ends at that agent, not at a
    /// message before it, and starts again on the next map.
    ///
    /// Fails when any message ends it.
    #[test]
    fn the_time_to_the_first_agent_ends_at_an_agent() {
        let mut feed = WorldFeed::default();
        feed.enter_map(DEMO_MAP);
        feed.apply(WorldEvent::Connect { instance_ms: 1000 });
        assert!(feed.entered.is_some(), "no agent yet");
        feed.apply(WorldEvent::Create(spawn_at(MapPoint::new(1.0, 2.0, 0))));
        assert!(feed.entered.is_none());
        feed.enter_map(DEMO_MAP);
        assert!(feed.entered.is_some(), "the next map's");
    }

    /// An archive that will not open is the straight line, not a panic, and
    /// is not opened again for the next map; the world still runs.
    #[test]
    fn an_archive_that_will_not_open_is_the_straight_line() {
        let missing = std::env::temp_dir().join("eden-world-feed-no-such-archive.dat");
        let mut feed = WorldFeed::reading(Some(Some(missing)));
        feed.enter_map(DEMO_MAP);
        assert!(!feed.has_navmesh());
        assert!(feed.dat.is_none(), "one failure is the archive's");
        feed.apply(WorldEvent::Connect { instance_ms: 1000 });
        assert_eq!(feed.frame(Instant::now()), None);
    }

    /// The demo's map from the retail archive has a navmesh, and the world
    /// advances over it.
    #[test]
    #[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
    fn the_demo_map_has_a_navmesh() {
        let mut feed = WorldFeed::reading_maps();
        if feed.dat.is_none() {
            let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
            assert!(!required, "{REQUIRE_ENV}=1 and EDEN_GAME_DAT is unset");
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
            return;
        }
        feed.enter_map(DEMO_MAP);
        assert!(
            feed.has_navmesh(),
            "map {} has a navmesh",
            DEMO_MAP.map_file_id
        );
        let start = Instant::now();
        feed.apply(WorldEvent::Connect { instance_ms: 1000 });
        assert_eq!(feed.frame(start), None);
        assert_eq!(feed.frame(at(start, 16)), None);
    }

    /// Two points on the demo map's navmesh under 25 units apart in a straight
    /// line and over 25 by path (a wall between): the first found, scanning
    /// cell centres in id order, [`DIRECTIONS`] directions and [`GAPS`].
    #[allow(
        clippy::many_single_char_names,
        reason = "geometry names: cell t, points a b, coordinates x y"
    )]
    fn wall_pair(nav: &eden_pathing::navmesh::Navmesh) -> Option<(MapPoint, MapPoint)> {
        use eden_pathing::{PathDistance, TrapId, find_trapezoid};
        let map = nav.map();
        let query = nav.query();
        (0..map.trapezoid_count()).find_map(|id| {
            let (plane, t) = map.trapezoid(TrapId(id))?;
            if plane != 0 || t.y_top - t.y_bottom < 1.0 {
                return None;
            }
            let y = f32::midpoint(t.y_top, t.y_bottom);
            let x = (t.x_top_left + t.x_bottom_left + t.x_top_right + t.x_bottom_right) * 0.25;
            let a = MapPoint::new(x, y, 0);
            find_trapezoid(map, a.x, a.y, 0)?;
            (0..DIRECTIONS).find_map(|k| {
                let angle = f32::from(k) * std::f32::consts::TAU / f32::from(DIRECTIONS);
                GAPS.iter().find_map(|&gap| {
                    let b = MapPoint::new(x + gap * angle.cos(), y + gap * angle.sin(), 0);
                    find_trapezoid(map, b.x, b.y, 0)?;
                    (query.path_distance(a, b, SNAP_RANGE) > SNAP_RANGE).then_some((a, b))
                })
            })
        })
    }

    /// The flow worker's frame asks the map's navmesh:
    /// on the demo map, a drawn copy 20 units from its server copy across a
    /// wall is placed back with the navmesh, and left alone by a feed without
    /// one.
    ///
    /// Fails when `frame` passes no navmesh.
    #[test]
    #[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
    fn the_feeds_frame_asks_the_maps_navmesh() {
        let mut feed = WorldFeed::reading_maps();
        if feed.dat.is_none() {
            let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
            assert!(!required, "{REQUIRE_ENV}=1 and EDEN_GAME_DAT is unset");
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
            return;
        }
        feed.enter_map(DEMO_MAP);
        let nav = feed.navmesh.clone().expect("the demo map has a navmesh");
        let (a, b) = wall_pair(&nav).expect("the demo map has a wall");
        let run = |feed: &mut WorldFeed| {
            let agent = AGENT;
            feed.apply(WorldEvent::Connect { instance_ms: 1000 });
            feed.apply(WorldEvent::Create(spawn_at(a)));
            feed.apply(WorldEvent::UpdateMovePath {
                agent,
                dest: b,
                plane: 0,
            });
            feed.apply(WorldEvent::Advance { delta_ms: 100 });
            feed.frame(Instant::now());
            feed.world
                .with_world(|w| w.stats().playback_snaps)
                .expect("not poisoned")
        };
        assert_eq!(run(&mut feed), 1, "{a:?} -> {b:?}");
        assert_eq!(run(&mut WorldFeed::default()), 0);
    }
}
