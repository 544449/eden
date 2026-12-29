#![no_main]

use eden_pathing::{
    BlockedPlanes, MapPoint, PathChunk, PathDistance, PathMap, PathOutcome, PathQuery,
    SearchLimits, Vec2, WAYPOINT_CAP, WalkMode, Waypoint, find_path, path_along,
};
use libfuzzer_sys::fuzz_target;

// Path queries over a hostile navmesh. `eden-assets`' `map_path`
// target fuzzes the parser and its index claims but cannot reach `PathMap`
// (`eden-assets` cannot depend on `eden-pathing`); this one takes a parsed
// chunk through the pairing pass and then asks every query the world asks:
// the search and funnel, the walk-and-slide, the 25-unit range.
//
// The last `QUERY_BYTES` of the input are the query seeds (any f32 bit
// pattern, NaN and infinities included), so the chunk bytes and the queries
// mutate independently. Beside them the queries use the centres of the first
// few cells of every plane, so a mesh the fuzzer found is actually walked and
// not only asked about points that are on no cell.
//
// Properties: nothing panics (the module promises it for any input), a query
// ends (the work caps; libFuzzer's timeout is the check), no answer holds more
// than `WAYPOINT_CAP` points, and every waypoint's cell id names a cell of the
// map.
//
// Not provable here: `SEARCH_EXPANSION_CAP` (2^20 pops). A node is closed once
// and never re-queued, so pops never exceed the distinct cells touched, and the
// cap needs more than 2^20 cells (46 MB of chunk, against libFuzzer's 4 KB
// `max_len`; all of retail is 1,077,762 cells over 370 maps). Removing it is an
// equivalent mutant below that size; `SEARCH_HEAP_CAP` trips first on a wide
// mesh. The bounds this target can show are the walk's (`WALK_CAP`,
// `NEXT_BARRIER_CALLS`), killed by `a_self_linked_cell_ends_at_the_crossing_cap`
// and `next_barrier_gives_up_after_21_handler_calls`.
const QUERY_BYTES: usize = 32;
/// Cells per plane that seed a query point, and planes read.
const CELLS: usize = 3;
const PLANES: usize = 3;

fn check(map: &PathMap, points: &[Waypoint]) {
    assert!(points.len() <= WAYPOINT_CAP, "{} waypoints", points.len());
    for w in points {
        if let Some(id) = w.trapezoid {
            assert!(map.trapezoid(id).is_some(), "waypoint names no cell: {w:?}");
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let split = data.len().saturating_sub(QUERY_BYTES);
    let (chunk_bytes, seeds) = data.split_at(split);
    let Ok(chunk) = PathChunk::parse(chunk_bytes) else {
        return;
    };
    let Ok(map) = PathMap::new(chunk) else {
        return;
    };

    let mut points: Vec<MapPoint> = Vec::new();
    for (p, plane) in map.chunk().planes.iter().enumerate().take(PLANES) {
        for t in plane.trapezoids.iter().take(CELLS) {
            let x = (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) * 0.25;
            let y = (t.y_top + t.y_bottom) * 0.5;
            points.push(MapPoint::new(x, y, u32::try_from(p).unwrap_or(0)));
        }
    }
    let floats: Vec<f32> = seeds
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    for pair in floats.chunks_exact(2) {
        points.push(MapPoint::new(pair[0], pair[1], 0));
    }

    let none = BlockedPlanes::default();
    for &a in &points {
        for &b in &points {
            match find_path(&map, &none, a, b, SearchLimits::MOVEMENT) {
                PathOutcome::Found(w) | PathOutcome::Partial(w) | PathOutcome::Walked(w) => {
                    check(&map, &w);
                }
                PathOutcome::NoPath(_) => {}
            }
            let delta = Vec2 {
                x: b.x - a.x,
                y: b.y - a.y,
            };
            for mode in [WalkMode::Slide, WalkMode::WalkOnly] {
                check(&map, &path_along(&map, &none, a, delta, mode, 9));
            }
            let _ = PathQuery {
                map: &map,
                blocked: &none,
            }
            .path_distance(a, b, 25.0);
        }
    }
});
