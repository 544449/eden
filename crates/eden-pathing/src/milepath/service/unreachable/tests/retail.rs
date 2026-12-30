//! A marker on an island of a retail map (`#[ignore]`, `EDEN_GAME_DAT`).
//!
//! ```text
//! cargo test -p eden-pathing --lib -- --ignored --nocapture unreachable::tests::retail
//! ```

use std::sync::Mutex;

use eden_container::legacy::LegacyArchive;

use super::*;
use crate::milepath::service::default_map_files;

const MARKETPLACE: MapId = MapId(303);
const BUKDEK: MapId = MapId(240);

/// The archive as the planner's reader; no map needs its real rect here.
fn source() -> Option<PathSource> {
    let path = std::env::var_os("EDEN_GAME_DAT")?;
    let archive = Mutex::new(LegacyArchive::open_path(std::path::Path::new(&path)).ok()?);
    Some(PathSource(Arc::new(move |file| {
        let bytes = archive.lock().ok()?.read_plain(file).ok()?;
        let map = crate::navmesh::path_map_from_container(&bytes).ok()?;
        Some((map, [0.0; 4]))
    })))
}

/// [`source`], or a printed skip.
fn opened() -> Option<PathSource> {
    let source = source();
    if source.is_none() {
        let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
        assert!(!required, "the archive would not open");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset or the archive would not open");
    }
    source
}

/// The Marketplace to a marker at (0, 0) in Bukdek Byway, on a 10-trapezoid island. The closest
/// point of the ground the byway's entrances reach is the corner (-226.57, 77.35), where the
/// search finds no path; the route ends 5 units in from it.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn the_marketplace_to_an_island_of_bukdek_byway() {
    let Some(source) = opened() else {
        return;
    };
    let files = default_map_files();
    let (here, _) = (source.0)(files[&MARKETPLACE]).unwrap();
    let mut core = PlannerCore::new(PlannerConfig::default()).with_source(Some(source));
    let start = core.arrivals(MARKETPLACE)[0];
    let goal = pt(0.0, 0.0, 0);
    let mut out = Vec::new();
    let mut send = |core: &mut PlannerCore, req| {
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(core.serve(vec![Envelope { req, cancel }], &mut out));
        out.pop().map(|r| r.answer)
    };
    send(
        &mut core,
        Request::MapLoaded {
            map_id: MARKETPLACE,
            file_id: files[&MARKETPLACE],
            map: Arc::new(here),
        },
    );
    for seq in 1..=2 {
        let t = std::time::Instant::now();
        let answer = send(
            &mut core,
            Request::Route {
                path: PATH,
                seq,
                from: (MARKETPLACE, start),
                to: RouteGoal {
                    map: BUKDEK,
                    at: Some(goal),
                },
            },
        );
        let Some(Answer::Route(RouteOutcome::Found { legs, cost, moved })) = answer else {
            panic!("no route: {answer:?}");
        };
        let moved = moved.unwrap();
        let by = (moved.x - goal.x).hypot(moved.y - goal.y);
        let maps: Vec<u32> = legs.iter().map(|l| l.map.0).collect();
        println!(
            "{start:?} -> {maps:?} {moved:?}, moved {by}, cost {cost}, {:?}",
            t.elapsed()
        );
        assert_eq!(maps.last(), Some(&BUKDEK.0));
        let end = legs.last().unwrap().points.last().unwrap();
        assert_eq!([end.x, end.y], [moved.x, moved.y]);
        let off = (moved.x + 226.57).hypot(moved.y - 77.35);
        assert!((4.9..5.1).contains(&off), "{off} from the corner");
    }
    let (_, m, _) = core.mesh(BUKDEK, &AtomicBool::new(false)).unwrap();
    let (_, t) = locate(&m, goal).unwrap();
    let island = flood(&m, &[t], &[], &BlockedPlanes::default(), |_, _| true);
    println!("the island: {} trapezoids", island.len());
    assert_eq!(island.len(), 10);
    let (g, m, _) = core.mesh(BUKDEK, &AtomicBool::new(false)).unwrap();
    let corner = pt(-226.572_11, 77.346_84, 0);
    for from in core.arrivals(BUKDEK) {
        let none = BlockedPlanes::default();
        let path = find(&g, &m, &none, from, corner, &mut Scratch::new());
        assert_eq!(path, MileOutcome::Unreachable, "from {from:?}");
    }
    assert_eq!(core.stats().floods, 1);
}

/// The middle of a cell and its area.
fn middle(m: &PathMap, t: TrapId) -> (MapPoint, f32) {
    let (plane, c) = m.trapezoid(t).unwrap();
    let width = (c.x_top_right - c.x_top_left + c.x_bottom_right - c.x_bottom_left) * 0.5;
    let x = (c.x_top_left + c.x_top_right + c.x_bottom_left + c.x_bottom_right) * 0.25;
    let y = f32::midpoint(c.y_top, c.y_bottom);
    (pt(x, y, plane), width * (c.y_top - c.y_bottom))
}

/// Every island of every map: a goal on it, moved to the map's largest ground, has a path from
/// there, asked with its plane and on plane 0.
///
/// Fails when a point may lie in a cell without height: 96 of 2,758 have no path.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn a_goal_on_any_retail_island_moves_to_a_point_with_a_path() {
    let Some(source) = opened() else {
        return;
    };
    let files: std::collections::BTreeSet<u32> = default_map_files().into_values().collect();
    let none = BlockedPlanes::default();
    let mut s = Scratch::new();
    let (mut tried, mut lost) = (0, Vec::new());
    for file in files {
        let Some((m, _)) = (source.0)(file) else {
            continue;
        };
        let mut seen: HashSet<TrapId> = HashSet::new();
        let mut pieces = Vec::new();
        for id in (0..m.trapezoid_count()).map(TrapId) {
            if !seen.contains(&id) {
                let piece = flood(&m, &[id], &[], &none, |_, _| true);
                seen.extend(piece.iter().copied());
                pieces.push(piece);
            }
        }
        pieces.sort_by_key(|p| std::cmp::Reverse(p.len()));
        // Each piece by its largest cell; slivers are left out.
        let mut at = pieces.iter().map(|p| {
            let cells = p.iter().map(|&t| middle(&m, t));
            cells.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
        });
        let (Some(main), Some((start, _))) = (pieces.first(), at.next()) else {
            continue;
        };
        let g = graph(&m);
        for (goal, _) in at.filter(|(_, area)| *area > 1000.0) {
            tried += 1;
            let moved = closest(&m, main, goal).map(|(_, p)| p);
            let path = moved.map(|to| find(&g, &m, &none, start, to, &mut s));
            if !matches!(path, Some(MileOutcome::Found(_))) {
                lost.push((file, goal, moved));
            }
        }
    }
    println!("{tried} goals, {} without a path", lost.len());
    assert!(tried > 1000 && lost.is_empty(), "{lost:?}");
}
