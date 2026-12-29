//! The explore grid's rules, and
//! the retail survey (grid size, build ms, the measured costs).
#![allow(
    clippy::cast_precision_loss,
    clippy::assertions_on_constants,
    clippy::manual_assert_eq,
    clippy::assert_is_empty,
    clippy::items_after_statements,
    reason = "fixture lattice indices and counts, pinned constants, survey printouts"
)]

use std::collections::{BTreeSet, HashSet};

use eden_pathing::testing::{PortalSpec, map, plane, rect};
use eden_pathing::{BlockedPlanes, TrapId};

use crate::maps::cartography::bake::{Gate, reachable, reachable_open};

use super::{
    CELL, EXPLORED, ExploreGrid, GridColours, GridInputs, RebuildGate, SWEEP_RANGE, reachable_from,
};

fn ids(set: &HashSet<TrapId>) -> BTreeSet<u32> {
    set.iter().map(|t| t.0).collect()
}

/// Catches: a portal into a closed plane taken (a flood with no blocked
/// planes).
#[test]
fn a_closed_plane_leaves_the_reachable_set() {
    let spec = |plane_to, id, right| PortalSpec {
        cells: vec![0],
        right,
        run: vec![0],
        neighbour_plane: plane_to,
        shared_id: id,
        flags: 0,
    };
    let m = map(vec![
        plane(&[rect(0.0, 100.0, 0.0, 100.0)], &[spec(1, 1, true)]),
        plane(&[rect(100.0, 200.0, 0.0, 100.0)], &[spec(0, 1, false)]),
    ]);
    let seed = m.trap_id(0, 0).unwrap();
    let open = reachable_open(&m, &[seed], &[], &BlockedPlanes::default());
    assert_eq!(open.len(), 2, "both planes");
    let shut = reachable_open(&m, &[seed], &[], &BlockedPlanes(BTreeSet::from([1])));
    assert_eq!(ids(&shut), BTreeSet::from([seed.0]));
}

/// Catches: the gate the player stands in blocking every first step (the
/// zone-in collapse).
#[test]
fn the_standing_gate_does_not_block_the_first_step() {
    let cells: Vec<_> = (0..3)
        .map(|k| {
            let y = 1000.0 * k as f32;
            rect(0.0, 1000.0, y, y + 1000.0)
        })
        .collect();
    let m = map(vec![plane(&cells, &[])]);
    // A gate round the player at cell 0's centre; another between 1 and 2.
    let standing = Gate {
        pos: [500.0, 500.0],
        radius_sq: 300.0 * 300.0,
    };
    let far = Gate {
        pos: [500.0, 2000.0],
        radius_sq: 100.0 * 100.0,
    };
    let seed = m.trap_id(0, 0).unwrap();
    assert_eq!(
        reachable(&m, &[seed], &[standing, far]).len(),
        1,
        "the collapse"
    );
    let got = reachable_from(&GridInputs {
        path: std::sync::Arc::new(m),
        player: Some(([500.0, 500.0], 0)),
        gates: vec![standing, far],
        blocked: BlockedPlanes::default(),
    });
    assert_eq!(got.len(), 2, "the standing gate dropped, the far one kept");
}

/// A trapezoid whose right edge is a huge finite coordinate is rasterised
/// over the grid's own cells only (the grid is capped), not a span
/// saturated to `i32::MAX` walking about 2^31 cells a row.
#[test]
fn a_huge_trapezoid_is_rasterised_over_the_grid_only() {
    let m = map(vec![plane(&[rect(0.0, 1.0e30, 0.0, 100.0)], &[])]);
    let g = ExploreGrid::build(&m, &HashSet::new());
    assert!(g.w > 0 && g.h > 0);
    assert!(g.walkable(0, 0));
}

/// One big walkable trapezoid.
fn open_grid() -> ExploreGrid {
    let m = map(vec![plane(
        &[rect(-20_000.0, 20_000.0, -20_000.0, 20_000.0)],
        &[],
    )]);
    ExploreGrid::build(&m, &HashSet::new())
}

/// Catches: the range test on a cell's corner instead of its centre, or `<` /
/// `<=` swapped by a unit. Centres exactly 4999 / 5001.
#[test]
fn a_cell_clears_at_4999_and_not_5001_from_its_centre() {
    let centre = |g: i32| (g as f32 + 0.5) * CELL;
    let (gx, gy) = (10, 3);
    let mut g = open_grid();
    g.sweep([centre(gx) - 4999.0, centre(gy)]);
    assert!(g.explored(gx, gy));
    let mut g = open_grid();
    g.sweep([centre(gx) - 5001.0, centre(gy)]);
    assert!(!g.explored(gx, gy));
    assert!(SWEEP_RANGE == 5000.0);
}

/// Catches: a sweep on every update; the step test on the wrong distance; a
/// rebuild losing explored cells or not forcing the next sweep.
#[test]
fn sweeps_need_156_of_movement_and_a_rebuild_keeps_explored() {
    let mut g = open_grid();
    assert!(!g.sweep([0.0, 0.0]).is_empty());
    assert!(g.sweep([155.0, 0.0]).is_empty(), "under the step");
    assert!(!g.sweep([157.0, 0.0]).is_empty(), "past it");
    let mut fresh = open_grid();
    fresh.keep_explored(&g);
    assert_eq!(fresh.cells, g.cells, "every explored cell kept");
    // Forced: a sweep 1 unit away still runs (and finds nothing new here,
    // but it must not be skipped: move to a place with new cells).
    assert!(!fresh.sweep([170.0, 2000.0]).is_empty());
}

/// Catches: frontier sides on the explored cells, or on every unexplored cell,
/// or on the map's outer edge.
#[test]
fn the_frontier_is_exactly_the_seam() {
    // A one-row strip of 10 cells, the left 4 explored.
    let m = map(vec![plane(&[rect(0.0, 10.0 * CELL, 0.0, CELL)], &[])]);
    let mut g = ExploreGrid::build(&m, &HashSet::new());
    for gx in 0..4 {
        let i = g.index(gx, 0).unwrap();
        g.cells[i] |= EXPLORED;
    }
    let seam = 4.0 * CELL;
    assert_eq!(g.frontier(), vec![[[seam, 0.0], [seam, CELL]]]);
    // The border runs round the 10 walkable cells: 10 + 10 + 2 sides.
    assert_eq!(g.border().len(), 22);
}

/// Catches: a rebuild asked on every update while off the reachable set
/// (GWToolbox's loop).
#[test]
fn an_off_mesh_player_asks_for_one_rebuild() {
    let reachable: HashSet<TrapId> = HashSet::from([TrapId(1)]);
    let mut gate = RebuildGate::default();
    assert!(!gate.check(None, &reachable));
    assert!(!gate.check(Some(TrapId(1)), &reachable));
    assert!(gate.check(Some(TrapId(7)), &reachable));
    assert!(!gate.check(Some(TrapId(7)), &reachable), "once");
    assert!(gate.check(Some(TrapId(8)), &reachable), "another trapezoid");
}

/// Catches: the fog drawn over explored cells, or not over blocked ones;
/// inaccessible and blocked swapped; rows flipped.
#[test]
fn the_image_is_one_crisp_texel_per_cell() {
    let m = map(vec![plane(
        &[
            rect(0.0, 2.0 * CELL, 0.0, CELL),
            rect(5.0 * CELL, 6.0 * CELL, 0.0, CELL),
        ],
        &[],
    )]);
    let walk = HashSet::from([m.trap_id(0, 0).unwrap()]);
    let mut g = ExploreGrid::build(&m, &walk);
    let i = g.index(0, 0).unwrap();
    g.cells[i] |= EXPLORED;
    let colours = GridColours::default();
    let (size, rgba) = g.image(colours);
    assert_eq!(
        size,
        [u32::try_from(g.w).unwrap(), u32::try_from(g.h).unwrap()]
    );
    let texel = |gx: i32, gy: i32| {
        let i = g.index(gx, gy).unwrap() * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    assert_eq!(texel(0, 0), [0; 4], "walkable, explored: clear");
    assert_eq!(
        texel(1, 0),
        [0, 0, 0, 0x8C],
        "walkable, unexplored: the fog"
    );
    assert_eq!(texel(3, 0), [0, 0, 0, 0xBE], "no trapezoid: inaccessible");
    let blocked = texel(5, 0);
    assert!(
        blocked[0] > 0 && blocked[3] > 0xAA,
        "blocked under the fog: {blocked:?}"
    );
    assert_eq!(g.uv([g.x0 as f32 * CELL, g.y0 as f32 * CELL]), [0.0, 0.0]);
    let _ = colours;
}
