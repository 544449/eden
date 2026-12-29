//! The batch rules on [`PlannerCore`] (deterministic, no thread), and
//! the thread's cancellation and join on [`MilePlanner`] (timed, with wide
//! margins against the build they cut short).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
#![allow(
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::integer_division,
    reason = "fixture coordinates, counts and timing ratios"
)]

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::testing::{map, plane, rect};

use super::*;
use crate::milepath::find;
use crate::milepath::query::tests::{bridge_through, convex_room, graph, pillar, pt};

const PATH: PathId = PathId(7);

fn env(req: Request) -> Envelope {
    Envelope {
        req,
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

fn loaded(file_id: u32, map: &PathMap) -> Request {
    Request::MapLoaded {
        map_id: MapId(file_id),
        file_id,
        map: Arc::new(map.clone()),
    }
}

fn serve(core: &mut PlannerCore, batch: Vec<Request>) -> Vec<Response> {
    let mut out = Vec::new();
    assert!(core.serve(batch.into_iter().map(env).collect(), &mut out));
    out
}

fn core() -> PlannerCore {
    PlannerCore::new(PlannerConfig::default())
}

fn path_answer(r: &Response) -> &MileOutcome {
    match &r.answer {
        Answer::Path(o) => o,
        other @ Answer::Route(_) => panic!("not a path answer: {other:?}"),
    }
}

// ---- assertion ---------------------------------------------------------------

/// A burst of 1,000 re-plans in one drain: one search, answering the newest
/// `seq`; the older ones get nothing.
///
/// Fails when every `Replan` is served (no latest-wins): 1,000 responses and
/// searches.
#[test]
fn only_the_newest_replan_of_a_burst_is_served() {
    let mut c = core();
    let mut batch = vec![
        loaded(1, &pillar()),
        Request::SetGoal {
            path: PATH,
            goal: Some(pt(50.0, 250.0, 0)),
        },
    ];
    batch.extend((1..=1_000).map(|seq| Request::Replan {
        path: PATH,
        seq,
        from: pt(150.0, 50.0, 0),
    }));
    let out = serve(&mut c, batch);
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].path, out[0].seq), (PATH, 1_000));
    assert!(matches!(path_answer(&out[0]), MileOutcome::Found(_)));
    assert_eq!(c.stats().searches, 1);
}

/// Two paths in one drain: each gets its own newest answer (no global
/// throttle starving one of them).
#[test]
fn each_path_gets_its_newest_answer() {
    let mut c = core();
    let other = PathId(8);
    let out = serve(
        &mut c,
        vec![
            loaded(1, &pillar()),
            Request::SetGoal {
                path: PATH,
                goal: Some(pt(50.0, 250.0, 0)),
            },
            Request::SetGoal {
                path: other,
                goal: Some(pt(250.0, 250.0, 0)),
            },
            Request::Replan {
                path: PATH,
                seq: 1,
                from: pt(150.0, 50.0, 0),
            },
            Request::Replan {
                path: other,
                seq: 5,
                from: pt(150.0, 50.0, 0),
            },
            Request::Replan {
                path: PATH,
                seq: 2,
                from: pt(150.0, 50.0, 0),
            },
        ],
    );
    let got: Vec<(PathId, u64)> = out.iter().map(|r| (r.path, r.seq)).collect();
    assert_eq!(got, vec![(other, 5), (PATH, 2)]);
}

/// The answer is `find`'s, and the second re-plan reuses the tree.
#[test]
fn a_replan_answers_as_find_and_reuses_the_tree() {
    let mut c = core();
    let (a, b) = (pt(150.0, 50.0, 0), pt(50.0, 250.0, 0));
    let mut out = serve(
        &mut c,
        vec![
            loaded(1, &pillar()),
            Request::SetGoal {
                path: PATH,
                goal: Some(b),
            },
            Request::Replan {
                path: PATH,
                seq: 1,
                from: a,
            },
        ],
    );
    out.extend(serve(
        &mut c,
        vec![Request::Replan {
            path: PATH,
            seq: 2,
            from: a,
        }],
    ));
    let m = pillar();
    let want = find(
        &graph(&m),
        &m,
        &BlockedPlanes::default(),
        a,
        b,
        &mut Scratch::new(),
    );
    assert_eq!(path_answer(&out[0]), &want);
    assert_eq!(path_answer(&out[1]), &want);
    assert_eq!(c.stats().tree_builds, 1);
    assert_eq!(c.stats().graph_builds, 1);
}

/// Blocked planes reach the next re-plan (the tree is rebuilt for them).
///
/// Fails when `Blocked`'s planes are ignored: the route over the bridge comes
/// back.
#[test]
fn blocked_planes_apply_to_the_next_replan() {
    let mut c = core();
    let (a, b) = (pt(50.0, 50.0, 0), pt(250.0, 50.0, 0));
    let replan = |seq| Request::Replan {
        path: PATH,
        seq,
        from: a,
    };
    let open = serve(
        &mut c,
        vec![
            loaded(1, &bridge_through()),
            Request::SetGoal {
                path: PATH,
                goal: Some(b),
            },
            replan(1),
        ],
    );
    assert!(matches!(path_answer(&open[0]), MileOutcome::Found(_)));
    let closed = serve(
        &mut c,
        vec![
            Request::Blocked {
                version: 1,
                planes: BlockedPlanes([1].into_iter().collect()),
            },
            replan(2),
        ],
    );
    assert_eq!(path_answer(&closed[0]), &MileOutcome::Unreachable);
}

/// A map change: the next re-plan runs on the new map's graph.
///
/// Fails when the old graph is kept on `MapLoaded`: the old map's route.
#[test]
fn a_map_change_replans_on_the_new_map() {
    let mut c = core();
    let (a, b) = (pt(150.0, 50.0, 0), pt(50.0, 250.0, 0));
    let replan = |seq| Request::Replan {
        path: PATH,
        seq,
        from: a,
    };
    serve(
        &mut c,
        vec![
            loaded(1, &pillar()),
            Request::SetGoal {
                path: PATH,
                goal: Some(b),
            },
            replan(1),
        ],
    );
    let out = serve(&mut c, vec![loaded(2, &convex_room()), replan(2)]);
    let m = convex_room();
    let want = find(
        &graph(&m),
        &m,
        &BlockedPlanes::default(),
        a,
        b,
        &mut Scratch::new(),
    );
    assert_eq!(path_answer(&out[0]), &want);
    assert_eq!(c.current_file_id(), Some(2));
}

/// The LRU: 14 maps loaded in turn keep the last 12 earlier ones (file 1 is
/// evicted), never the current one; a cached map is not rebuilt, an evicted
/// one is.
///
/// Fails when the most recently used is evicted instead: file 13 goes, file 1
/// stays.
#[test]
fn the_lru_keeps_twelve_earlier_maps_and_never_the_current() {
    let mut c = core();
    let m = pillar();
    for file in 1..=14 {
        serve(&mut c, vec![loaded(file, &m)]);
    }
    assert_eq!(c.stats().graph_builds, 14);
    assert_eq!(c.cached_file_ids(), (2..=13).collect::<Vec<u32>>());
    assert_eq!(c.current_file_id(), Some(14));
    serve(&mut c, vec![loaded(2, &m)]);
    assert_eq!(c.stats().graph_builds, 14, "file 2 was cached");
    assert!(!c.cached_file_ids().contains(&2));
    assert!(c.cached_file_ids().contains(&14));
    serve(&mut c, vec![loaded(1, &m)]);
    assert_eq!(c.stats().graph_builds, 15, "file 1 was evicted");
    assert_eq!(c.cached_file_ids().len(), MAX_CACHED_MAPS);
}

/// Of two maps loaded in one drain only the last is built.
#[test]
fn a_superseded_map_is_not_built() {
    let mut c = core();
    serve(
        &mut c,
        vec![loaded(1, &pillar()), loaded(2, &convex_room())],
    );
    assert_eq!(c.stats().graph_builds, 1);
    assert_eq!(c.current_file_id(), Some(2));
}

// ---- adversarial ---------------------------------------------------------------

/// `Cancel` drops the path's queued re-plan and its goal; a new `SetGoal`
/// revives it.
///
/// Fails when `Cancel` leaves the queued `Replan` alone: it is answered.
#[test]
fn cancel_drops_the_queued_replan_and_the_goal() {
    let mut c = core();
    let goal = Request::SetGoal {
        path: PATH,
        goal: Some(pt(50.0, 250.0, 0)),
    };
    let replan = |seq| Request::Replan {
        path: PATH,
        seq,
        from: pt(150.0, 50.0, 0),
    };
    let out = serve(
        &mut c,
        vec![
            loaded(1, &pillar()),
            goal,
            replan(1),
            Request::Cancel { path: PATH },
        ],
    );
    assert_eq!(out, Vec::<Response>::new());
    let out = serve(&mut c, vec![replan(2)]);
    assert_eq!(path_answer(&out[0]), &MileOutcome::OffMesh(End::Goal));
    let out = serve(
        &mut c,
        vec![
            Request::SetGoal {
                path: PATH,
                goal: Some(pt(50.0, 250.0, 0)),
            },
            replan(3),
        ],
    );
    assert!(matches!(path_answer(&out[0]), MileOutcome::Found(_)));
}

/// Before any map, and before a goal: an answer, no panic.
#[test]
fn a_replan_before_a_map_or_a_goal_is_off_mesh() {
    let mut c = core();
    let replan = Request::Replan {
        path: PATH,
        seq: 1,
        from: pt(0.0, 0.0, 0),
    };
    let out = serve(&mut c, vec![replan]);
    assert_eq!(path_answer(&out[0]), &MileOutcome::OffMesh(End::Start));
    let out = serve(
        &mut c,
        vec![
            loaded(1, &pillar()),
            Request::Replan {
                path: PATH,
                seq: 2,
                from: pt(150.0, 50.0, 0),
            },
        ],
    );
    assert_eq!(path_answer(&out[0]), &MileOutcome::OffMesh(End::Goal));
}

/// `Route` with no router: `NoRoute`, with its `seq`.
#[test]
fn a_route_without_a_router_answers_no_route() {
    let out = serve(
        &mut core(),
        vec![Request::Route {
            path: PATH,
            seq: 4,
            from: (MapId(1), pt(0.0, 0.0, 0)),
            to: RouteGoal {
                map: MapId(2),
                at: None,
            },
        }],
    );
    assert_eq!(out[0].seq, 4);
    assert_eq!(out[0].answer, Answer::Route(RouteOutcome::NoRoute));
}

/// `Shutdown` ends the batch: what follows it is not served.
#[test]
fn shutdown_ends_the_batch() {
    let mut c = core();
    let mut out = Vec::new();
    let more = c.serve(
        vec![
            env(Request::Shutdown),
            env(Request::Replan {
                path: PATH,
                seq: 1,
                from: pt(0.0, 0.0, 0),
            }),
        ],
        &mut out,
    );
    assert!(!more);
    assert_eq!(out, Vec::<Response>::new());
}

// ---- the thread ---------------------------------------------------------------

/// A map whose graph build takes long enough to cut short, and its build
/// time in this test binary.
/// One build worker: the comb's 19 batches run in turn, so one batch is
/// about a nineteenth of the build and the bounds below leave six batches
/// of slack (with 8 workers a batch was up to half the build).
fn one_worker() -> PlannerConfig {
    PlannerConfig {
        limits: BuildLimits {
            threads: std::num::NonZeroUsize::MIN,
            ..BuildLimits::default()
        },
        ..PlannerConfig::default()
    }
}

fn slow_map() -> (PathMap, Duration) {
    // A comb: one wide hall with `TEETH` narrow cells below and above it;
    // every tooth's two inner corners see every other across the hall.
    const TEETH: u16 = 300;
    let mut cells = Vec::new();
    for k in 0..TEETH {
        let x = f32::from(k) * 20.0;
        cells.push(rect(x, x + 10.0, 0.0, 100.0));
        cells.push(rect(x, x + 10.0, 200.0, 300.0));
    }
    cells.push(rect(-10.0, f32::from(TEETH) * 20.0, 100.0, 200.0));
    let m = map(vec![plane(&cells, &[])]);
    let t = Instant::now();
    let g = MileGraph::build(&m, one_worker().limits, &AtomicBool::new(false)).unwrap();
    let full = t.elapsed();
    assert!(g.points().len() > 18 * crate::milepath::visgraph::BATCH);
    (m, full)
}

/// Blocks until the thread has started its first graph build. From then on
/// the next request cannot share that build's batch (latest-wins would skip
/// the build, not cancel it), and its send sets that build's cancel flag. A
/// sleep here raced the thread picking the map up.
fn wait_until_building(p: &MilePlanner, full: Duration) {
    let t = Instant::now();
    while p.builds_started() < 1 {
        assert!(t.elapsed() < full * 4, "the build never started");
        std::thread::yield_now();
    }
}

fn wait_for(p: &mut MilePlanner, deadline: Duration) -> Vec<Response> {
    let t = Instant::now();
    let mut out = Vec::new();
    while out.is_empty() && t.elapsed() < deadline {
        p.poll(&mut out);
        std::thread::sleep(Duration::from_millis(1));
    }
    out
}

/// Through the thread: send, poll, and a clean join with the counters.
#[test]
fn the_thread_answers_and_joins() {
    let mut p = MilePlanner::spawn(PlannerConfig::default()).unwrap();
    p.send(loaded(1, &pillar()));
    p.send(Request::SetGoal {
        path: PATH,
        goal: Some(pt(50.0, 250.0, 0)),
    });
    p.send(Request::Replan {
        path: PATH,
        seq: 9,
        from: pt(150.0, 50.0, 0),
    });
    let out = wait_for(&mut p, Duration::from_secs(30));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].seq, 9);
    assert!(matches!(path_answer(&out[0]), MileOutcome::Found(_)));
    let stats = p.shutdown().unwrap();
    assert_eq!(stats.graph_builds, 1);
}

/// `Shutdown` while a graph builds: the join waits a batch, not the build.
///
/// Fails when `Shutdown` does not set the running build's cancel flag: the join
/// waits out the build.
#[test]
fn shutdown_mid_build_joins_quickly() {
    let (m, full) = slow_map();
    let mut p = MilePlanner::spawn(one_worker()).unwrap();
    p.send(loaded(1, &m));
    wait_until_building(&p, full);
    let t = Instant::now();
    let stats = p.shutdown().unwrap();
    let join = t.elapsed();
    println!("full build {full:?}, join {join:?}");
    assert!(join < full / 3, "join {join:?}, full build {full:?}");
    assert_eq!(stats.cancelled_builds, 1);
}

/// A new map while the old one builds: the old build stops, the new map
/// answers.
///
/// Fails when `MapLoaded` does not set the running build's cancel flag: the
/// answer waits out the old build.
#[test]
fn a_new_map_cancels_the_build_running() {
    let (m, full) = slow_map();
    let mut p = MilePlanner::spawn(one_worker()).unwrap();
    p.send(loaded(1, &m));
    wait_until_building(&p, full);
    let t = Instant::now();
    p.send(loaded(2, &pillar()));
    p.send(Request::SetGoal {
        path: PATH,
        goal: Some(pt(50.0, 250.0, 0)),
    });
    p.send(Request::Replan {
        path: PATH,
        seq: 1,
        from: pt(150.0, 50.0, 0),
    });
    let out = wait_for(&mut p, full * 4);
    let answered = t.elapsed();
    println!("full build {full:?}, answered {answered:?}");
    assert!(matches!(path_answer(&out[0]), MileOutcome::Found(_)));
    assert!(answered < full / 3, "answered {answered:?}, full {full:?}");
    let stats = p.shutdown().unwrap();
    assert_eq!(stats.cancelled_builds, 1);
}
