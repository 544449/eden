//! Unit tests for the bloat's altitude query.

#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    reason = "exact heights on hand-built grids"
)]

use super::{Grid, altitude};

const RECT: [f32; 4] = [-1536.0, -1536.0, 1536.0, 1536.0];
/// 32 cells and the border ring.
const SIDE: u32 = 33;

fn grid(f: impl Fn(u32, u32) -> f32) -> Vec<f32> {
    (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .map(|(x, y)| f(x, y))
        .collect()
}

/// **Flat ground reads its height; off the map and a positive altitude on a
/// sea-clamped map read 0.**
#[test]
fn altitude_flat_ground_and_clamps() {
    let heights = grid(|_, _| -250.0);
    let g = Grid {
        heights: &heights,
        columns: SIDE,
        rows: SIDE,
        rect: RECT,
        sea_clamp: false,
    };
    assert_eq!(altitude(&g, [10.0, -20.0]), -250.0);
    assert_eq!(altitude(&g, [5000.0, 0.0]), 0.0);
    let below = grid(|_, _| 40.0);
    let sea = Grid {
        heights: &below,
        columns: SIDE,
        rows: SIDE,
        rect: RECT,
        sea_clamp: true,
    };
    assert_eq!(altitude(&sea, [10.0, -20.0]), 0.0);
}

/// **On a slope it is the game thread's query to within rounding**: the same
/// algorithm, only the precision differs (`eden_compat::intersect`).
#[test]
fn altitude_matches_the_game_thread_query_to_rounding() {
    let heights = grid(|x, y| (x as f32) * 13.5 - (y as f32) * 7.25);
    let g = Grid {
        heights: &heights,
        columns: SIDE,
        rows: SIDE,
        rect: RECT,
        sea_clamp: false,
    };
    let reference =
        eden_compat::intersect::HeightGrid::new(&heights, SIDE, SIDE, RECT, false).expect("grid");
    for p in [[12.3, -45.6], [-700.25, 333.5], [1000.0, -1000.0]] {
        let ours = altitude(&g, p);
        let theirs = eden_compat::intersect::query_altitude(&reference, p, 1.0, false)
            .expect("hit")
            .altitude;
        assert!(
            (ours - theirs).abs() <= 1e-3 * theirs.abs().max(1.0),
            "{p:?}: {ours} vs {theirs}"
        );
    }
}
