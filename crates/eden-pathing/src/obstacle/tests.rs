//! The obstacle ray.

#![allow(clippy::float_cmp, reason = "exact values the client computes")]

use eden_assets::map::{Obstacle, ObstacleCell, ObstacleGrid};

use super::{ObstacleHit, ObstacleRayError, obstacle_ray};

/// The grid: 1 × 1 over (0, 0)–(1024, 1024), obstacle (500, 500, r 10).
const RECT: [f32; 4] = [0.0, 0.0, 1024.0, 1024.0];
/// The whole plane: no clipping beyond the map.
const EVERYWHERE: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];
/// The mover radius.
const R: f32 = 5.0;

fn grid(cells: Vec<ObstacleCell>, width: u16, obstacles: Vec<Obstacle>) -> ObstacleGrid {
    let rows = cells.len().checked_div(usize::from(width)).unwrap_or(0);
    let height = u16::try_from(rows).expect("small");
    ObstacleGrid {
        width,
        height,
        cells,
        obstacles,
    }
}

fn one() -> ObstacleGrid {
    grid(
        vec![ObstacleCell { first: 0, count: 1 }],
        1,
        vec![Obstacle {
            x: 500.0,
            y: 500.0,
            radius: 10.0,
        }],
    )
}

fn ray(g: &ObstacleGrid, p: [f32; 2], d: [f32; 2]) -> ObstacleHit {
    obstacle_ray(g, RECT, p, d, R, EVERYWHERE).expect("no refusal")
}

/// Row by row: the hit (`t` in units of `d`),
/// the tangent, behind, overlapping moving in (0) and out (none), no motion.
///
/// Fails when the tangent is counted (`disc >= 0`): row 3 hits.
#[test]
fn the_ray_cases_row_by_row() {
    let g = one();
    let hit = ray(&g, [100.0, 500.0], [1.0, 0.0]);
    assert_eq!(
        hit,
        ObstacleHit {
            t: 385.0,
            centre: [500.0, 500.0],
            radius: 10.0
        }
    );
    assert_eq!(ray(&g, [100.0, 500.0], [2.0, 0.0]).t, 192.5);
    assert_eq!(
        ray(&g, [100.0, 515.0], [1.0, 0.0]),
        ObstacleHit::NONE,
        "tangent"
    );
    assert_eq!(
        ray(&g, [600.0, 500.0], [1.0, 0.0]),
        ObstacleHit::NONE,
        "behind"
    );
    assert_eq!(ray(&g, [495.0, 500.0], [1.0, 0.0]).t, 0.0, "in, moving in");
    assert_eq!(
        ray(&g, [505.0, 500.0], [1.0, 0.0]),
        ObstacleHit::NONE,
        "moving out"
    );
    assert_eq!(
        ray(&g, [100.0, 500.0], [0.0, 0.0]),
        ObstacleHit::NONE,
        "still"
    );
}

/// Touching is not overlapping: A, touched (`|p − A| = r + R`), is listed
/// before B, overlapped; A's root is 0, but B's overlap returns at once.
///
/// Fails when the overlap test is `>=`: A returns.
#[test]
fn touching_is_not_overlapping() {
    let at = |x| Obstacle {
        x,
        y: 500.0,
        radius: 10.0,
    };
    let g = grid(
        vec![ObstacleCell { first: 0, count: 2 }],
        1,
        vec![at(500.0), at(490.0)],
    );
    let hit = ray(&g, [485.0, 500.0], [1.0, 0.0]);
    assert_eq!((hit.t, hit.centre), (0.0, [490.0, 500.0]));
}

/// The march stops after the FIRST cell holding a hit: a 2 × 1 grid over
/// (0, 0)–(2048, 1024), the ray east from (100, 500). Obstacle X at x = 1700
/// is listed in cell 0, Y at x = 1200 in cell 1; X's farther hit (1585)
/// wins over Y's nearer one (1085).
///
/// Fails with a global minimum over the cells: 1085.
#[test]
fn the_first_cell_with_a_hit_wins() {
    let at = |x| Obstacle {
        x,
        y: 500.0,
        radius: 10.0,
    };
    let g = grid(
        vec![
            ObstacleCell { first: 0, count: 1 },
            ObstacleCell { first: 1, count: 1 },
        ],
        2,
        vec![at(1700.0), at(1200.0)],
    );
    let hit = obstacle_ray(
        &g,
        [0.0, 0.0, 2048.0, 1024.0],
        [100.0, 500.0],
        [1.0, 0.0],
        R,
        EVERYWHERE,
    )
    .expect("no refusal");
    assert_eq!(hit.t, 1585.0);
    assert_eq!(hit.centre, [1700.0, 500.0]);
    // Only cell 1 listed: the march reaches it.
    let later = grid(
        vec![
            ObstacleCell { first: 0, count: 0 },
            ObstacleCell { first: 1, count: 1 },
        ],
        2,
        vec![at(1700.0), at(1200.0)],
    );
    let hit = obstacle_ray(
        &later,
        [0.0, 0.0, 2048.0, 1024.0],
        [100.0, 500.0],
        [1.0, 0.0],
        R,
        EVERYWHERE,
    )
    .expect("no refusal");
    assert_eq!(hit.t, 1085.0);
}

/// The clip rectangle limits the march: clipped to x < 1000 the ray ends
/// before the obstacle's cell; a clip outside the map is no march at all.
#[test]
fn the_clip_rectangle_limits_the_search() {
    let g = grid(
        vec![
            ObstacleCell { first: 0, count: 0 },
            ObstacleCell { first: 0, count: 1 },
        ],
        2,
        vec![Obstacle {
            x: 1200.0,
            y: 500.0,
            radius: 10.0,
        }],
    );
    let rect = [0.0, 0.0, 2048.0, 1024.0];
    let ask = |clip| obstacle_ray(&g, rect, [100.0, 500.0], [1.0, 0.0], R, clip);
    assert!(ask(EVERYWHERE).expect("ok").is_hit());
    assert_eq!(ask([0.0, 0.0, 1000.0, 1024.0]), Ok(ObstacleHit::NONE));
    assert_eq!(ask([5000.0, 5000.0, 6000.0, 6000.0]), Ok(ObstacleHit::NONE));
}

/// `|d|² == 0` in `f32` (a direction too small to square): only an overlap
/// it moves into counts.
#[test]
fn a_vanishing_direction_finds_only_an_overlap() {
    let g = one();
    let tiny = [1e-30, 0.0];
    assert_eq!(ray(&g, [100.0, 500.0], tiny), ObstacleHit::NONE);
    assert_eq!(ray(&g, [495.0, 500.0], tiny).t, 0.0);
}

/// The map-level obstacle ray over a `PathMap`: its tag-13 grid and its world
/// rect; without a rect, nothing to ask.
///
/// Fails when the wrapper passes the rect's sides out of order: no hit.
#[test]
fn the_map_wrapper_asks_its_grid_over_its_rect() {
    use super::find_path_obstacle;
    use crate::MapPoint;
    use crate::testing::{map, plane, rect};
    let spec = map(vec![plane(&[rect(0.0, 1024.0, 0.0, 1024.0)], &[])]);
    let mut chunk = spec.chunk().clone();
    // Two rows; the obstacle is listed only in the one holding y = 500,
    // row 0 (the top, y > 0).
    chunk.obstacles = grid(
        vec![
            ObstacleCell { first: 0, count: 1 },
            ObstacleCell { first: 0, count: 0 },
        ],
        1,
        one().obstacles,
    );
    let bare = crate::PathMap::new(chunk).expect("a map");
    let p = MapPoint::new(100.0, 500.0, 0);
    assert_eq!(
        find_path_obstacle(&bare, p, [1.0, 0.0], R, EVERYWHERE),
        Ok(ObstacleHit::NONE),
        "no rect"
    );
    // Taller than wide, so the sides out of order are an empty rect.
    let with_rect = bare.with_rect(eden_assets::map::WorldRect {
        min_x: 0.0,
        min_y: -1024.0,
        max_x: 1024.0,
        max_y: 1024.0,
    });
    let hit = find_path_obstacle(&with_rect, p, [1.0, 0.0], R, EVERYWHERE).expect("ok");
    assert_eq!(hit.t, 385.0);
}

/// Malformed: an empty grid and a grid of empty cells answer "no hit"; a
/// NaN obstacle radius trips the client's `c >= 0` assert (refused); a NaN
/// point or direction never panics nor reports a finite hit.
#[test]
fn malformed_input_is_answered() {
    let empty = grid(Vec::new(), 0, Vec::new());
    assert_eq!(ray(&empty, [100.0, 500.0], [1.0, 0.0]), ObstacleHit::NONE);
    let none = grid(vec![ObstacleCell { first: 0, count: 0 }], 1, Vec::new());
    assert_eq!(ray(&none, [100.0, 500.0], [1.0, 0.0]), ObstacleHit::NONE);
    let nan_r = grid(
        vec![ObstacleCell { first: 0, count: 1 }],
        1,
        vec![Obstacle {
            x: 500.0,
            y: 500.0,
            radius: f32::NAN,
        }],
    );
    assert!(matches!(
        obstacle_ray(&nan_r, RECT, [100.0, 500.0], [1.0, 0.0], R, EVERYWHERE),
        Err(ObstacleRayError::NegativeC { .. })
    ));
    // A NaN point passes the tile setup's NaN tests and `b`'s, so `c` is NaN at
    // the obstacle: the client refuses it, and so does Eden. A NaN direction makes
    // every root NaN, which is never kept.
    let g = one();
    assert!(matches!(
        obstacle_ray(&g, RECT, [f32::NAN, 500.0], [1.0, 0.0], R, EVERYWHERE),
        Err(ObstacleRayError::NegativeC { .. })
    ));
    assert_eq!(
        obstacle_ray(&g, RECT, [100.0, 500.0], [f32::NAN, 0.0], R, EVERYWHERE),
        Ok(ObstacleHit::NONE)
    );
}

/// Overflow: `b²` overflows where `a·c` does not (a huge obstacle, almost
/// touched, a huge direction), so the root is `−∞`; a negative root is no
/// hit.
///
/// Fails when the negative root is kept: a hit at `−∞`.
#[test]
fn an_overflowing_root_is_no_hit() {
    /// An obstacle radius whose square is near `f32::MAX`'s square root.
    const HUGE: f32 = 1e10;
    /// How far outside its reach the mover starts (a few ulps of `HUGE²`).
    const GAP: f32 = 2048.0;
    /// A direction whose square times the gap's stays finite.
    const FAST: f32 = 4e9;
    let g = grid(
        vec![ObstacleCell { first: 0, count: 1 }],
        1,
        vec![Obstacle {
            x: 0.0,
            y: 0.0,
            radius: HUGE,
        }],
    );
    let rect = [-2.0 * HUGE, -HUGE, 2.0 * HUGE, HUGE];
    let hit = obstacle_ray(&g, rect, [-(HUGE + GAP), 0.0], [FAST, 0.0], R, EVERYWHERE);
    assert_eq!(hit, Ok(ObstacleHit::NONE));
}
