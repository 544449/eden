//! The controller's tests, against a fake planner.

use eden_pathing::milepath::{End, MileRoute};

use super::*;

const HERE: MapId = MapId(7);
const THERE: MapId = MapId(9);
const Q1: u32 = 101;
const Q2: u32 = 102;
const Q3: u32 = 103;

fn at(x: f32, y: f32) -> MapPoint {
    MapPoint::new(x, y, 0)
}

fn goal(quest: u32, x: f32, y: f32) -> QuestGoal {
    QuestGoal {
        quest,
        marker: Some(at(x, y)),
        map_to: Some(HERE),
    }
}

#[derive(Debug, Default)]
struct Fake {
    sent: Vec<Request>,
    answers: Vec<Response>,
}

impl Planner for Fake {
    fn send(&mut self, r: Request) {
        self.sent.push(r);
    }

    fn poll(&mut self, out: &mut Vec<Response>) {
        out.append(&mut self.answers);
    }
}

fn found(points: &[(f32, f32)]) -> Answer {
    Answer::Path(MileOutcome::Found(MileRoute {
        points: points.iter().map(|&(x, y)| at(x, y)).collect(),
        cost: 0.0,
    }))
}

fn replans(sent: &[Request]) -> Vec<(PathId, u64)> {
    sent.iter()
        .filter_map(|r| match r {
            Request::Replan { path, seq, .. } => Some((*path, *seq)),
            _ => None,
        })
        .collect()
}

fn routes(sent: &[Request]) -> Vec<(PathId, u64, RouteGoal)> {
    sent.iter()
        .filter_map(|r| match r {
            Request::Route { path, seq, to, .. } => Some((*path, *seq, *to)),
            _ => None,
        })
        .collect()
}

fn set_goals(sent: &[Request]) -> Vec<(PathId, Option<MapPoint>)> {
    sent.iter()
        .filter_map(|r| match r {
            Request::SetGoal { path, goal } => Some((*path, *goal)),
            _ => None,
        })
        .collect()
}

struct Rig {
    paths: QuestPaths,
    fake: Fake,
    goals: Vec<QuestGoal>,
    active: Option<u32>,
}

impl Rig {
    fn new(goals: Vec<QuestGoal>, active: Option<u32>) -> Self {
        Self {
            paths: QuestPaths::default(),
            fake: Fake::default(),
            goals,
            active,
        }
    }

    /// The active quest Q1, marker at (1000, 0).
    fn one() -> Self {
        Self::new(vec![goal(Q1, 1000.0, 0.0)], Some(Q1))
    }

    fn tick_on(&mut self, now: u64, player: MapPoint, here: MapId) -> Vec<Request> {
        self.paths.tick(
            now,
            Some(player),
            here,
            &self.goals,
            self.active,
            &mut self.fake,
        );
        std::mem::take(&mut self.fake.sent)
    }

    fn tick(&mut self, now: u64, player: MapPoint) -> Vec<Request> {
        self.tick_on(now, player, HERE)
    }

    fn answer(&mut self, path: u32, seq: u64, answer: Answer) {
        self.fake.answers.push(Response {
            path: PathId(path),
            seq,
            answer,
        });
    }

    fn path(&self, quest: u32) -> &QuestPath {
        self.paths
            .paths()
            .find(|p| p.id() == PathId(quest))
            .expect("the path exists")
    }

    /// Q1 planned from (0, 0) at t = 0 and answered at t = 40 (its last check).
    fn planned(&mut self) {
        let sent = self.tick(0, at(0.0, 0.0));
        assert_eq!(replans(&sent), vec![(PathId(Q1), 1)]);
        self.answer(Q1, 1, found(&[(0.0, 0.0), (500.0, 0.0), (1000.0, 0.0)]));
        assert!(self.tick(40, at(0.0, 0.0)).is_empty());
        assert_eq!(self.path(Q1).route_here().len(), 3);
    }
}

/// An answer that lands on a frame with no controlled character is applied
/// on the next frame with one; dropped, the unmoved player would never get
/// a route (the request is not sent again).
#[test]
fn an_answer_during_a_load_waits_for_the_player() {
    let mut r = Rig::one();
    let sent = r.tick(0, at(0.0, 0.0));
    assert_eq!(replans(&sent), vec![(PathId(Q1), 1)]);
    r.answer(Q1, 1, found(&[(0.0, 0.0), (500.0, 0.0), (1000.0, 0.0)]));
    r.paths
        .tick(20, None, HERE, &r.goals, r.active, &mut r.fake);
    r.tick(40, at(0.0, 0.0));
    assert_eq!(r.path(Q1).route_here().len(), 3);
}

#[test]
fn first_tick_sets_the_goal_then_replans() {
    let mut r = Rig::one();
    let sent = r.tick(0, at(0.0, 0.0));
    assert_eq!(set_goals(&sent), vec![(PathId(Q1), Some(at(1000.0, 0.0)))]);
    assert_eq!(replans(&sent), vec![(PathId(Q1), 1)]);
    assert!(
        matches!(sent[0], Request::SetGoal { .. }),
        "SetGoal before Replan"
    );
}

#[test]
fn no_replan_below_recalc_distance() {
    let mut r = Rig::one();
    r.planned();
    assert!(r.tick(100, at(4.99, 0.0)).is_empty());
    assert!(r.tick(200, at(3.0, 3.9)).is_empty());
}

#[test]
fn exactly_one_replan_past_recalc_distance_after_the_throttle() {
    let mut r = Rig::one();
    r.planned();
    // 10 ms after the last check: throttled.
    assert!(r.tick(50, at(5.01, 0.0)).is_empty());
    let sent = r.tick(73, at(5.01, 0.0));
    assert_eq!(replans(&sent), vec![(PathId(Q1), 2)]);
    assert!(set_goals(&sent).is_empty(), "same goal: no tree rebuild");
    // In flight: no second one.
    assert!(r.tick(106, at(20.0, 0.0)).is_empty());
}

#[test]
fn goal_moved_past_ten_world_map_units_cancels_and_sets_the_goal() {
    let mut r = Rig::one();
    r.planned();
    assert_eq!(replans(&r.tick(73, at(10.0, 0.0))), vec![(PathId(Q1), 2)]);
    // 961 game units > 10 × 96: a new goal, even with seq 2 in flight.
    r.goals[0] = goal(Q1, 1961.0, 0.0);
    let sent = r.tick(80, at(10.0, 0.0));
    assert_eq!(set_goals(&sent), vec![(PathId(Q1), Some(at(1961.0, 0.0)))]);
    assert_eq!(replans(&sent), vec![(PathId(Q1), 3)]);
    // The old answer is stale.
    r.answer(Q1, 2, found(&[(10.0, 0.0), (1000.0, 0.0)]));
    assert!(r.tick(90, at(10.0, 0.0)).is_empty());
    assert_eq!(r.path(Q1).route_here().len(), 3);
    r.answer(Q1, 3, found(&[(10.0, 0.0), (1961.0, 0.0)]));
    r.tick(95, at(10.0, 0.0));
    assert_eq!(r.path(Q1).route_here(), &[at(10.0, 0.0), at(1961.0, 0.0)]);
}

#[test]
fn goal_moved_mid_calculation_drops_the_answer_and_replots() {
    let mut r = Rig::one();
    r.planned();
    assert_eq!(replans(&r.tick(73, at(10.0, 0.0))), vec![(PathId(Q1), 2)]);
    // 500 units: not a new goal, so seq 2 stays in flight.
    r.goals[0] = goal(Q1, 1500.0, 0.0);
    assert!(r.tick(80, at(10.0, 0.0)).is_empty());
    // Its answer is for the old goal: dropped, and the next check re-plots.
    r.answer(Q1, 2, found(&[(10.0, 0.0), (1000.0, 0.0)]));
    assert!(r.tick(90, at(10.0, 0.0)).is_empty());
    assert_eq!(r.path(Q1).route_here().len(), 3, "the old route stays");
    let sent = r.tick(113, at(10.0, 0.0));
    assert_eq!(set_goals(&sent), vec![(PathId(Q1), Some(at(1500.0, 0.0)))]);
    assert_eq!(replans(&sent), vec![(PathId(Q1), 3)]);
}

#[test]
fn trim_drops_a_passed_waypoint_and_keeps_two() {
    let cfg = QuestPathConfig::default();
    let mut p = QuestPath::new(PathId(Q1));
    p.route_here = vec![
        at(0.0, 0.0),
        at(100.0, 0.0),
        at(2000.0, 0.0),
        at(3000.0, 0.0),
    ];
    assert!(!p.trim(at(-500.0, 0.0), &cfg), "waypoint 1 still ahead");
    assert!(p.trim(at(300.0, 0.0), &cfg));
    assert_eq!(p.route_here[0], at(100.0, 0.0));
    assert!(p.trim(at(5000.0, 0.0), &cfg));
    assert_eq!(p.route_here, vec![at(2000.0, 0.0), at(3000.0, 0.0)]);
}

#[test]
fn standing_on_waypoint_one_off_the_line_drops_it() {
    let cfg = QuestPathConfig::default();
    let mut p = QuestPath::new(PathId(Q1));
    p.route_here = vec![
        at(0.0, 0.0),
        at(1000.0, 0.0),
        at(1000.0, 2000.0),
        at(1000.0, 3000.0),
    ];
    // t = 0.9 < 1, but 141 units from waypoint 1 (< 156).
    assert!(p.trim(at(900.0, 100.0), &cfg));
    assert_eq!(p.route_here[0], at(1000.0, 0.0));
}

#[test]
fn an_old_seq_is_ignored() {
    let mut r = Rig::one();
    r.planned();
    assert_eq!(replans(&r.tick(73, at(10.0, 0.0))), vec![(PathId(Q1), 2)]);
    r.answer(Q1, 1, found(&[(0.0, 0.0), (9.0, 9.0)]));
    r.tick(80, at(10.0, 0.0));
    assert_eq!(r.path(Q1).route_here().len(), 3);
    assert!(
        r.path(Q1).is_calculating(80, &r.paths.cfg),
        "seq 2 still in flight"
    );
}

#[test]
fn an_unanswered_request_times_out_and_the_next_move_replans() {
    let mut r = Rig::one();
    assert_eq!(replans(&r.tick(0, at(0.0, 0.0))), vec![(PathId(Q1), 1)]);
    assert!(r.tick(4999, at(100.0, 0.0)).is_empty(), "still in flight");
    // Timed out, but the player is where the request started: nothing to do.
    assert!(r.tick(5040, at(0.0, 0.0)).is_empty());
    assert_eq!(
        replans(&r.tick(5080, at(100.0, 0.0))),
        vec![(PathId(Q1), 2)]
    );
}

#[test]
fn an_infinite_marker_is_no_goal() {
    let inf = f32::INFINITY;
    for marker in [[inf, inf], [f32::NAN, 0.0]] {
        let mut r = Rig::new(vec![QuestGoal::from_log(Q1, marker, HERE.0)], Some(Q1));
        assert!(r.tick(0, at(0.0, 0.0)).is_empty());
        assert!(r.tick(100, at(500.0, 0.0)).is_empty());
        assert_eq!(r.path(Q1).goal(), None);
    }
    // `map_to` 0 is none: a marker-less quest has no goal either.
    assert_eq!(QuestGoal::from_log(Q1, [inf, inf], 0).map_to, None);
}

#[test]
fn two_quests_each_replan_in_the_same_tick() {
    let mut r = Rig::new(vec![goal(Q1, 1000.0, 0.0), goal(Q2, 0.0, 1000.0)], Some(Q1));
    r.paths.cfg.all_quests = true;
    let sent = r.tick(0, at(0.0, 0.0));
    assert_eq!(replans(&sent), vec![(PathId(Q1), 1), (PathId(Q2), 2)]);
    r.answer(Q1, 1, found(&[(0.0, 0.0), (1000.0, 0.0)]));
    r.answer(Q2, 2, found(&[(0.0, 0.0), (0.0, 1000.0)]));
    r.tick(40, at(0.0, 0.0));
    let sent = r.tick(73, at(6.0, 0.0));
    assert_eq!(replans(&sent), vec![(PathId(Q1), 3), (PathId(Q2), 4)]);
}

#[test]
fn a_same_map_failure_latches_a_cross_map_route() {
    let mut r = Rig::one();
    assert_eq!(replans(&r.tick(0, at(0.0, 0.0))), vec![(PathId(Q1), 1)]);
    r.answer(Q1, 1, Answer::Path(MileOutcome::Unreachable));
    let sent = r.tick(10, at(0.0, 0.0));
    let to = RouteGoal {
        map: HERE,
        at: Some(at(1000.0, 0.0)),
    };
    assert_eq!(routes(&sent), vec![(PathId(Q1), 2, to)]);
    r.answer(
        Q1,
        2,
        Answer::Route(RouteOutcome::Found {
            legs: vec![Leg {
                map: HERE,
                points: vec![at(0.0, 0.0), at(1000.0, 0.0)],
                rect: None,
            }],
            cost: 0.0,
            moved: None,
        }),
    );
    r.tick(40, at(0.0, 0.0));
    assert_eq!(r.path(Q1).route_here().len(), 2);
    // Latched: the next re-plan is a route again.
    let sent = r.tick(80, at(10.0, 0.0));
    assert_eq!(replans(&sent), vec![]);
    assert_eq!(routes(&sent), vec![(PathId(Q1), 3, to)]);
}

#[test]
fn a_failed_route_backs_off_ten_seconds() {
    let mut r = Rig::one();
    r.tick(0, at(0.0, 0.0));
    r.answer(Q1, 1, Answer::Path(MileOutcome::OffMesh(End::Start)));
    assert_eq!(routes(&r.tick(10, at(0.0, 0.0))).len(), 1);
    r.answer(Q1, 2, Answer::Route(RouteOutcome::NoRoute));
    assert!(r.tick(40, at(0.0, 0.0)).is_empty());
    assert!(r.tick(1000, at(50.0, 0.0)).is_empty());
    assert!(r.tick(10_039, at(50.0, 0.0)).is_empty());
    assert_eq!(routes(&r.tick(10_080, at(50.0, 0.0))).len(), 1);
}

#[test]
fn a_far_cross_map_marker_routes_to_map_to() {
    let away = |x: f32| QuestGoal {
        quest: Q1,
        marker: Some(at(x, 0.0)),
        map_to: Some(THERE),
    };
    let cfg = QuestPathConfig::default();
    let me = at(0.0, 0.0);
    let to_map = Some(Target::Away(RouteGoal {
        map: THERE,
        at: None,
    }));
    assert_eq!(resolve(&away(6000.0), me, HERE, &cfg), to_map);
    assert_eq!(
        resolve(&away(4000.0), me, HERE, &cfg),
        Some(Target::Here(at(4000.0, 0.0)))
    );
    let no_marker = QuestGoal {
        marker: None,
        ..away(0.0)
    };
    assert_eq!(resolve(&no_marker, me, HERE, &cfg), to_map);
    // On its own map a far marker is still the goal.
    assert_eq!(
        resolve(&goal(Q1, 6000.0, 0.0), me, HERE, &cfg),
        Some(Target::Here(at(6000.0, 0.0)))
    );
    let mut r = Rig::new(vec![away(6000.0)], Some(Q1));
    let sent = r.tick(0, me);
    assert_eq!(set_goals(&sent), vec![]);
    assert_eq!(
        routes(&sent),
        vec![(
            PathId(Q1),
            1,
            RouteGoal {
                map: THERE,
                at: None
            }
        )]
    );
}

#[test]
fn the_custom_marker_owns_its_point() {
    let cfg = QuestPathConfig::default();
    let me = at(0.0, 0.0);
    let marker = |map_to| QuestGoal {
        quest: CUSTOM_MARKER,
        marker: Some(at(9000.0, 0.0)),
        map_to: Some(map_to),
    };
    assert_eq!(
        resolve(&marker(HERE), me, HERE, &cfg),
        Some(Target::Here(at(9000.0, 0.0)))
    );
    assert_eq!(
        resolve(&marker(THERE), me, HERE, &cfg),
        Some(Target::Away(RouteGoal {
            map: THERE,
            at: Some(at(9000.0, 0.0))
        }))
    );
    assert_eq!(PathId(CUSTOM_MARKER), PathId::MARKER);
}

#[test]
fn a_new_map_drops_every_path() {
    let mut r = Rig::one();
    r.planned();
    let sent = r.tick_on(100, at(0.0, 0.0), MapId(8));
    assert!(matches!(sent[0], Request::Cancel { path } if path == PathId(Q1)));
    assert_eq!(set_goals(&sent), vec![(PathId(Q1), Some(at(1000.0, 0.0)))]);
    assert_eq!(replans(&sent), vec![(PathId(Q1), 2)]);
    assert_eq!(r.path(Q1).route_here(), &[]);
}

#[test]
fn a_removed_quest_cancels_its_path() {
    let mut r = Rig::one();
    r.planned();
    r.goals.clear();
    let sent = r.tick(100, at(0.0, 0.0));
    assert!(matches!(sent[..], [Request::Cancel { path }] if path == PathId(Q1)));
    assert_eq!(r.paths.paths().count(), 0);
}

#[test]
fn all_quests_keeps_the_first_quest_per_marker() {
    let goals = vec![
        goal(Q1, 1000.0, 0.0),
        goal(Q2, 1000.0, 0.0),
        goal(Q3, 0.0, 1000.0),
    ];
    let mut r = Rig::new(goals.clone(), Some(Q3));
    r.paths.cfg.all_quests = true;
    r.tick(0, at(0.0, 0.0));
    let ids: Vec<_> = r.paths.paths().map(QuestPath::id).collect();
    assert_eq!(ids, vec![PathId(Q1), PathId(Q3)]);
    // Off: the active quest only.
    let mut r = Rig::new(goals.clone(), Some(Q3));
    r.tick(0, at(0.0, 0.0));
    assert_eq!(r.paths.paths().count(), 1);
    // No active quest (or one not in the log): no path at all.
    for active in [None, Some(999)] {
        let mut r = Rig::new(goals.clone(), active);
        r.paths.cfg.all_quests = true;
        assert!(r.tick(0, at(0.0, 0.0)).is_empty());
        assert_eq!(r.paths.paths().count(), 0);
    }
}

#[test]
fn a_route_keeps_this_maps_leg_and_the_others_apart() {
    let mut r = Rig::new(
        vec![QuestGoal {
            quest: Q1,
            marker: None,
            map_to: Some(THERE),
        }],
        Some(Q1),
    );
    r.tick(0, at(0.0, 0.0));
    let leg = |map, x: f32| Leg {
        map,
        points: vec![at(x, 0.0), at(x + 100.0, 0.0)],
        rect: None,
    };
    r.answer(
        Q1,
        1,
        Answer::Route(RouteOutcome::Found {
            legs: vec![leg(HERE, 0.0), leg(THERE, 500.0)],
            cost: 0.0,
            moved: None,
        }),
    );
    r.tick(40, at(0.0, 0.0));
    assert_eq!(r.path(Q1).route_here(), &leg(HERE, 0.0).points[..]);
    assert_eq!(r.path(Q1).legs_away(), &[leg(THERE, 500.0)]);
}

#[test]
fn no_player_no_requests() {
    let mut r = Rig::one();
    r.paths.tick(0, None, HERE, &r.goals, r.active, &mut r.fake);
    assert!(r.fake.sent.is_empty());
}

/// The quest path's default width (`line_width{1.f, true}`).
const W: crate::maps::line_width::LineWidth = crate::maps::line_width::LineWidth::gwinches(1.0);

fn polyline(p: Option<OverlayPrim>) -> Polyline {
    match p {
        Some(OverlayPrim::Polyline(l)) => l,
        _ => panic!("no line"),
    }
}

#[test]
fn point_zero_follows_the_player() {
    let mut p = QuestPath::new(PathId(Q1));
    p.route_here = vec![at(0.0, 0.0), at(500.0, 0.0), at(1000.0, 0.0)];
    for player in [at(0.0, 0.0), at(120.0, -40.0), MapPoint::new(-3.5, 9.25, 2)] {
        let l = polyline(p.overlay(player, ACTIVE_RGBA, W));
        assert_eq!(
            l.points,
            vec![[player.x, player.y], [500.0, 0.0], [1000.0, 0.0]]
        );
        assert_eq!(l.planes, vec![player.plane, 0, 0]);
        assert_eq!(l.space, Space::Game);
        assert_eq!(l.rgba, ACTIVE_RGBA);
        assert_eq!(l.width, W);
    }
}

#[test]
fn an_empty_route_has_no_primitive() {
    let mut p = QuestPath::new(PathId(Q1));
    assert_eq!(p.overlay(at(0.0, 0.0), ACTIVE_RGBA, W), None);
    p.route_here = vec![at(1.0, 1.0)];
    assert_eq!(p.overlay(at(0.0, 0.0), ACTIVE_RGBA, W), None);
    let r = Rig::one();
    assert_eq!(
        r.paths
            .overlays(at(0.0, 0.0), (Some(Q1), ACTIVE_RGBA, W), &|_, _| None),
        vec![]
    );
}

#[test]
fn legs_project_or_are_skipped() {
    let mut p = QuestPath::new(PathId(Q1));
    let leg = |map| Leg {
        map,
        points: vec![at(96.0, 0.0), at(192.0, 96.0)],
        rect: None,
    };
    p.legs_away = vec![leg(THERE), leg(MapId(10))];
    let project = |m: MapId, q: MapPoint| {
        (m == THERE).then_some(WorldMapPos {
            x: q.x / 96.0,
            y: -q.y / 96.0,
        })
    };
    let prims = p.legs_overlay(OTHERS_RGBA, W, &project);
    assert_eq!(prims.len(), 1);
    let Some(l) = prims[0].polyline() else {
        panic!("a line");
    };
    assert_eq!(l.space, Space::WorldMap);
    assert_eq!(l.points, vec![[1.0, 0.0], [2.0, -1.0]]);
}

#[test]
fn the_active_quest_is_green_the_others_unseen() {
    let mut r = Rig::new(vec![goal(Q1, 1000.0, 0.0), goal(Q2, 0.0, 1000.0)], Some(Q2));
    r.paths.cfg.all_quests = true;
    r.tick(0, at(0.0, 0.0));
    r.answer(Q1, 1, found(&[(0.0, 0.0), (1000.0, 0.0)]));
    r.answer(Q2, 2, found(&[(0.0, 0.0), (0.0, 1000.0)]));
    r.tick(40, at(0.0, 0.0));
    let colours: Vec<u32> = r
        .paths
        .overlays(at(0.0, 0.0), (Some(Q2), ACTIVE_RGBA, W), &|_, _| None)
        .into_iter()
        .filter_map(|p| p.polyline().map(|l| l.rgba))
        .collect();
    assert_eq!(colours, vec![OTHERS_RGBA, ACTIVE_RGBA]);
    // The Options' line colour paints the active quest's line on every
    // surface (the compass and mission map draw these primitives); the others stay unseen.
    let red: Vec<u32> = r
        .paths
        .overlays(at(0.0, 0.0), (Some(Q2), 0xFFFF_0000, W), &|_, _| None)
        .into_iter()
        .filter_map(|p| p.polyline().map(|l| l.rgba))
        .collect();
    assert_eq!(red, vec![OTHERS_RGBA, 0xFFFF_0000]);
}

/// A source-grep guard: the client's own search (eden-pathing outside `milepath`), world,
/// session and network never name the mod (it reads them; nothing reads it).
#[test]
fn the_client_never_names_the_mod() {
    fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("source dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                rs_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("session.rs")];
    for dir in [
        src.join("../../eden-pathing/src"),
        src.join("world"),
        src.join("session"),
        src.join("../../eden-network/src"),
    ] {
        rs_files(&dir, &mut files);
    }
    // The mod itself is eden-pathing's `milepath`: the rest of that crate is what is checked.
    files.retain(|f| !f.components().any(|c| c.as_os_str() == "milepath"));
    assert!(files.len() > 20, "{} files", files.len());
    for f in files {
        let text = std::fs::read_to_string(&f).expect("read");
        for name in ["quest_path", "milepath::"] {
            assert!(!text.contains(name), "{} names {name}", f.display());
        }
    }
}

/// "Calculating path..." shows only while a cross-map route is in flight.
#[test]
fn routing_is_a_cross_map_route_in_flight() {
    let mut r = Rig::one();
    r.tick(0, at(0.0, 0.0));
    assert!(
        r.path(Q1).is_calculating(0, &r.paths.cfg),
        "a re-plan is in flight"
    );
    assert!(!r.paths.routing(0), "but a same-map re-plan is not a route");
    let away = QuestGoal {
        quest: Q1,
        marker: None,
        map_to: Some(THERE),
    };
    let mut r = Rig::new(vec![away], Some(Q1));
    r.tick(0, at(0.0, 0.0));
    assert!(r.paths.routing(10));
    assert!(!r.paths.routing(CALC_TIMEOUT_MS), "timed out");
    r.answer(Q1, 1, Answer::Route(RouteOutcome::NoRoute));
    r.tick(40, at(0.0, 0.0));
    assert!(!r.paths.routing(41), "answered");
}

/// A route to a moved goal on this map: the re-plans stay on this map, the goal stays the
/// marker's. On another map the next request is a route again.
///
/// Fails when the failed first path stays latched: a cross-map route on every re-plan.
#[test]
fn a_moved_goal_goes_back_to_same_map_replans() {
    let moved_route = |map| {
        Answer::Route(RouteOutcome::Found {
            legs: vec![Leg {
                map,
                points: vec![at(0.0, 0.0), at(800.0, 0.0)],
                rect: None,
            }],
            cost: 800.0,
            moved: Some(at(800.0, 0.0)),
        })
    };
    let mut r = Rig::one();
    r.tick(0, at(0.0, 0.0));
    r.answer(Q1, 1, Answer::Path(MileOutcome::Unreachable));
    r.tick(10, at(0.0, 0.0));
    r.answer(Q1, 2, moved_route(HERE));
    r.tick(40, at(0.0, 0.0));
    assert_eq!(r.path(Q1).route_here(), &[at(0.0, 0.0), at(800.0, 0.0)]);
    assert_eq!(r.path(Q1).goal(), Some(Target::Here(at(1000.0, 0.0))));
    let sent = r.tick(80, at(10.0, 0.0));
    assert_eq!(replans(&sent), vec![(PathId(Q1), 3)]);
    assert!(set_goals(&sent).is_empty() && routes(&sent).is_empty());

    let away = QuestGoal {
        quest: CUSTOM_MARKER,
        marker: Some(at(1000.0, 0.0)),
        map_to: Some(THERE),
    };
    let mut r = Rig::new(vec![away], Some(CUSTOM_MARKER));
    r.tick(0, at(0.0, 0.0));
    r.answer(CUSTOM_MARKER, 1, moved_route(THERE));
    r.tick(40, at(0.0, 0.0));
    assert_eq!(routes(&r.tick(80, at(10.0, 0.0))).len(), 1);
}

/// The real planner's path to `goal` for a player at `player`, once it is there.
fn planned(
    paths: &mut QuestPaths,
    planner: &mut eden_pathing::milepath::MilePlanner,
    step: (&mut u64, MapPoint, QuestGoal),
) -> QuestPath {
    planned_on(HERE, paths, planner, step)
}

fn planned_on(
    here: MapId,
    paths: &mut QuestPaths,
    planner: &mut eden_pathing::milepath::MilePlanner,
    (now, player, goal): (&mut u64, MapPoint, QuestGoal),
) -> QuestPath {
    let waited = std::time::Instant::now();
    loop {
        // The controller's clock stands still while the thread works.
        if paths.paths().all(|p| p.calculating.is_none()) {
            *now = now.saturating_add(40);
        }
        paths.tick(*now, Some(player), here, &[goal], Some(goal.quest), planner);
        if let Some(p) = paths.paths().next()
            && p.route_here()
                .first()
                .is_some_and(|&p| dist2(p, player) < 1e-6)
        {
            return p.clone();
        }
        assert!(waited.elapsed().as_secs() < 30, "no path from {player:?}");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The session's map and, overlapping it on the world map, another one, both 9600 units wide.
fn overlapping() -> (
    Vec<crate::maps::world_map::ZoneMapData>,
    crate::maps::marker::Here,
) {
    use crate::maps::transform::{Rect4f, Rect4u};
    let zone = |x0, x1| crate::maps::world_map::ZoneMapData {
        rect_a: Rect4u {
            x0,
            y0: 100,
            x1,
            y1: 200,
        },
        ..Default::default()
    };
    // The other map has the lower id, so only the session's turn picks HERE.
    let mut zones = vec![crate::maps::world_map::ZoneMapData::default(); 8];
    zones[5] = zone(120, 220);
    zones[7] = zone(100, 200);
    let query = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9600.0,
        y1: 9600.0,
    };
    let here = crate::maps::marker::Here {
        mission: HERE.0,
        mission_map: 0,
        query,
    };
    (zones, here)
}

/// A marker on an island of this map, through the controller and the real planner. Its world
/// point is also on another map's open ground: the path stays on this map and ends at the closest
/// point, and walking on re-plans it with one flood and one route in all.
///
/// Fails without the fix (no path), and when the overlapping map is picked for the marker.
#[test]
fn a_marker_on_an_island_keeps_its_path_while_walking() {
    use crate::maps::marker::CustomMarker;
    use crate::maps::transform::WorldMapPos;
    use eden_pathing::milepath::{MilePlanner, PlannerConfig};
    use eden_pathing::testing::{map, plane, rect};
    let mut planner = MilePlanner::spawn(PlannerConfig::default()).expect("the thread");
    let main = rect(0.0, 3000.0, 0.0, 9600.0);
    let island = map(vec![plane(&[main, rect(4000.0, 5000.0, 0.0, 9600.0)], &[])]);
    planner.send(Request::MapLoaded {
        map_id: HERE,
        file_id: 1,
        map: std::sync::Arc::new(island),
    });
    let (zones, here) = overlapping();
    let marker = CustomMarker {
        world: 0,
        at: WorldMapPos {
            x: 146.875,
            y: 150.0,
        },
    };
    let rect_of = |_: u32| Some(here.query);
    let goal = marker.goal(&zones, Some(here), &rect_of).expect("a goal");
    assert_eq!(goal.map_to, Some(HERE));
    assert_eq!(goal.marker, Some(at(4500.0, 4800.0)));
    let elsewhere = marker.goal(&zones, None, &rect_of).expect("a goal");
    assert_eq!(elsewhere.map_to, Some(MapId(5)), "the maps overlap there");
    let mut paths = QuestPaths::default();
    let mut now = 0;
    for x in [100.0, 110.0, 120.0, 130.0] {
        let path = planned(&mut paths, &mut planner, (&mut now, at(x, 4800.0), goal));
        assert_eq!(path.route_here().last(), Some(&at(2995.0, 4800.0)));
        assert_eq!(path.goal(), Some(Target::Here(at(4500.0, 4800.0))));
        assert_eq!(path.legs_away(), []);
    }
    let stats = planner.shutdown().expect("no panic");
    assert_eq!((stats.floods, stats.routes), (1, 1));
}

/// Retail: two markers placed from The Marketplace (303). On the world map (3005.34, 1501.32) is
/// an island of the Marketplace and open ground of Xaquang Skyway (31): the path stays on the
/// Marketplace. (3104, 1088) is an island of Bukdek Byway (240): the route ends there, beside the
/// corner closest to it.
#[test]
#[ignore = "requires the real Gw.dat (+ Gw.exe beside it)"]
fn retail_markers_on_islands_from_the_marketplace() {
    use crate::maps::marker::{CustomMarker, Here, zone_at};
    use crate::maps::transform::{Rect4f, WorldMapPos};
    use eden_container::legacy::LegacyArchive;
    use eden_pathing::milepath::service::{PathSource, default_map_files};
    use eden_pathing::milepath::{MilePlanner, PlannerConfig};
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let zones = crate::maps::world_map::tables::MapTables::open(&exe)
        .expect("map tables")
        .zones;
    let archive = std::sync::Mutex::new(LegacyArchive::open_path(&dat).expect("archive"));
    let load = move |file: u32| {
        let bytes = archive.lock().ok()?.read_plain(file).ok()?;
        let map = eden_pathing::navmesh::path_map_from_container(&bytes).ok()?;
        let r = map.rect()?;
        Some((map, [r.min_x, r.min_y, r.max_x, r.max_y]))
    };
    let files = default_map_files();
    let rect = |r: [f32; 4]| Rect4f {
        x0: r[0],
        y0: r[1],
        x1: r[2],
        y1: r[3],
    };
    let rects: BTreeMap<u32, Rect4f> = [303, 240, 31]
        .into_iter()
        .map(|m| (m, rect(load(files[&MapId(m)]).expect("a map").1)))
        .collect();
    let session = MapId(303);
    let (mesh, _) = load(files[&session]).expect("the Marketplace");
    let source = PathSource(std::sync::Arc::new(load));
    for (mission_map, world, map, game, end) in [
        (
            0,
            [3005.34, 1501.32],
            303,
            [21249.0, -5887.0],
            [19861.0, -5887.0],
        ),
        (0, [3104.0, 1088.0], 240, [0.0, 0.0], [-231.6, 76.9]),
    ] {
        let here = Here {
            mission: session.0,
            mission_map,
            query: rects[&303],
        };
        let marker = CustomMarker {
            world: zones[303].world,
            at: WorldMapPos {
                x: world[0],
                y: world[1],
            },
        };
        let goal = marker
            .goal(&zones, Some(here), &|m| rects.get(&m).copied())
            .expect("a goal");
        let picks: Vec<Option<u32>> = [None, Some(31), Some(240), Some(303)]
            .map(|p| zone_at(&zones, marker.world, marker.at, p))
            .to_vec();
        println!("{world:?}: {goal:?}; the pick from none, 31, 240, 303: {picks:?}");
        assert_eq!(goal.map_to, Some(MapId(map)));
        let p = goal.marker.expect("a point");
        assert!((p.x - game[0]).hypot(p.y - game[1]) < 2.0, "{p:?}");
        let mut planner = MilePlanner::spawn_with(PlannerConfig::default(), Some(source.clone()))
            .expect("the thread");
        planner.send(Request::MapLoaded {
            map_id: session,
            file_id: files[&session],
            map: std::sync::Arc::new(mesh.clone()),
        });
        let mut paths = QuestPaths::default();
        let from = at(17384.0, 5240.0);
        let path = planned_on(session, &mut paths, &mut planner, (&mut 0, from, goal));
        let last = path
            .legs_away()
            .last()
            .map_or(path.route_here(), |l| &l.points);
        let last = last.last().expect("an end");
        println!("  ends at {last:?}, {} other legs", path.legs_away().len());
        assert_eq!(path.legs_away().is_empty(), map == 303);
        assert!((last.x - end[0]).hypot(last.y - end[1]) < 1.0, "{last:?}");
    }
}
