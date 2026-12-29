//! The synthetic set on a navmesh: no agent ever stands or walks off it.
//!
//! The retail test reads map geometry from the archive (`EDEN_GAME_DAT`): the
//! container cannot serve map containers yet; `EDEN_REQUIRE_GAME_DAT=1` turns a
//! skip into a failure:
//!
//! ```text
//! cargo test -p eden-client --lib -- --ignored --nocapture synthetic::navmesh_tests
//! ```

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "tests"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "geometry names: point p, cell t, coordinates x y, parameter k"
)]

use eden_assets::map::Trapezoid;
use eden_pathing::navmesh::Navmesh;
use eden_pathing::{MapPoint, PathMap, TrapId, find_trapezoid, testing as builder, trapezoid_near};

use super::{AgentKind, DEFAULT_NPC_MODELS, SyntheticAgents};
use crate::map_content::path::load_path_map;
// The synthetic-navmesh builder (one copy, `pathing::tests`).
use crate::world::NoGround;

/// How far off its nearest cell a drawn agent may stand and still count as on
/// the mesh, world units: rounding along a leg that follows a cell edge (a
/// funnel waypoint lies on a portal; retail waypoints lie within 0.042 of their
/// cells, `pathing::retail`).
const ON_MESH_SLACK: f32 = 0.5;

/// The script time each test walks, seconds: several whole cycles of the
/// slowest agent (800 units at 100 u/s plus two pauses).
const WALK_SECONDS: f32 = 60.0;

/// The frame the tests step by, seconds.
const FRAME: f32 = 0.1;

/// The demo flow's map and spawn (`ui_flow::DEFAULT_MAP` in `eden-cli`).
const DEMO_MAP: u32 = 214_476;
const DEMO_SPAWN: [f32; 2] = [-8329.79, 14504.88];

fn npcs() -> Vec<AgentKind> {
    DEFAULT_NPC_MODELS
        .iter()
        .map(|&model_file_id| AgentKind::Npc { model_file_id })
        .collect()
}

/// On a cell of its own plane, or within [`ON_MESH_SLACK`] of one by exact
/// geometry ([`exact_off`]). The client's point location answers `None` on
/// a cell's edge where the side beyond it is outside, and the funnel walks
/// along such edges, so the client's own test is not the measure here.
pub(super) fn on_mesh(map: &PathMap, p: MapPoint) -> bool {
    if find_trapezoid(map, p.x, p.y, p.plane).is_some() {
        return true;
    }
    let slack = f64::from(ON_MESH_SLACK);
    let near = |id| {
        map.trapezoid(id)
            .is_some_and(|(plane, t)| plane == p.plane && exact_off(p, t) <= slack)
    };
    trapezoid_near(map, p.x, p.y, p.plane).is_some_and(near)
        || (0..map.trapezoid_count()).map(TrapId).any(near)
}

/// How far `p` lies outside `t`, world units, by exact `f64` geometry: `0`
/// inside or on the boundary; else the larger of the vertical and the
/// horizontal (at the clamped `y`) overshoot. (`pathing::retail`'s measure,
/// which is private to that module.)
fn exact_off(p: MapPoint, t: &Trapezoid) -> f64 {
    let (x, y) = (f64::from(p.x), f64::from(p.y));
    let (yb, yt) = (f64::from(t.y_bottom), f64::from(t.y_top));
    let dy = (yb - y).max(y - yt).max(0.0);
    let yc = y.max(yb.min(yt)).min(yt.max(yb));
    let (xl, xr) = if yt > yb {
        let k = (yc - yb) / (yt - yb);
        (
            f64::from(t.x_bottom_left) + k * f64::from(t.x_top_left - t.x_bottom_left),
            f64::from(t.x_bottom_right) + k * f64::from(t.x_top_right - t.x_bottom_right),
        )
    } else {
        (
            f64::from(t.x_bottom_left.min(t.x_top_left)),
            f64::from(t.x_bottom_right.max(t.x_top_right)),
        )
    };
    let dx = (xl - x).max(x - xr).max(0.0);
    dx.max(dy)
}

/// Walks `set` [`WALK_SECONDS`] in [`FRAME`]s; every drawn agent off the
/// mesh at a frame, as `(seconds, id, point)`; and how many frames had an
/// agent moving.
fn walk(set: &mut SyntheticAgents) -> (Vec<(f32, u32, MapPoint)>, u32) {
    let map = set.navmesh().expect("a navmesh").map().clone();
    let mut off = Vec::new();
    let mut moving = 0_u32;
    let mut t = 0.0_f32;
    while t < WALK_SECONDS {
        set.step(FRAME);
        t += FRAME;
        let snapshot = set.snapshot(&NoGround);
        moving += u32::from(snapshot.agents.iter().any(|a| a.moving));
        for agent in &snapshot.agents {
            if !on_mesh(&map, agent.point) {
                off.push((t, agent.id.0, agent.point));
            }
        }
    }
    (off, moving)
}

/// The scripted segments run 400 units either side of the centre; on a cell
/// 600 units wide each end is moved inside it, and no agent ever leaves it
/// (while they do walk).
///
/// Fails when `place` keeps an off-mesh end: the agents walk to ±400.
#[test]
fn off_mesh_ends_are_placed_inside_the_nearest_cell() {
    let map = builder::map(vec![builder::plane(
        &[builder::rect(-300.0, 300.0, -1000.0, 1000.0)],
        &[],
    )]);
    assert!(find_trapezoid(&map, 0.0, 0.0, 0).is_some());
    assert!(
        find_trapezoid(&map, 400.0, 0.0, 0).is_none(),
        "the fixture has an outside"
    );
    let mut set = SyntheticAgents::on_navmesh([0.0, 0.0], &npcs(), Navmesh::new(map));
    let (off, moving) = walk(&mut set);
    assert!(off.is_empty(), "off the mesh: {:?}", off.first());
    assert!(moving > 0, "the agents walk");
    assert_eq!(set.refused(), 0);
    assert_eq!(set.stalls(), 0);
}

/// A navmesh with no cell places nothing: every agent stands where it was
/// created, nothing is refused, nothing panics.
#[test]
fn a_navmesh_with_no_cell_leaves_every_agent_standing() {
    let empty = builder::map(Vec::new());
    let mut set = SyntheticAgents::on_navmesh([0.0, 0.0], &npcs(), Navmesh::new(empty));
    for _ in 0..100 {
        set.step(FRAME);
        assert!(set.snapshot(&NoGround).agents.iter().all(|a| !a.moving));
    }
    assert_eq!(set.snapshot(&NoGround).agents.len(), npcs().len());
    assert_eq!(set.refused(), 0);
}

/// On the demo's retail map, about its spawn: every agent stays on the
/// navmesh for a minute of script time, and at least one way needs more than
/// one leg (the straight line would leave the mesh).
///
/// Fails when `path` answers the straight line `[to]` (agents cross off-mesh
/// ground).
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn synthetic_agents_stay_on_a_retail_navmesh() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let chain = match eden_store::bootstrap_legacy_archive(std::path::Path::new(&dat)) {
        Ok(chain) => chain,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and the archive would not open: {error}"
            );
            println!("SKIPPED -- NOT A PASS: the archive would not open ({error})");
            return;
        }
    };
    let map = load_path_map(chain.source().as_ref(), DEMO_MAP)
        .unwrap_or_else(|e| panic!("map {DEMO_MAP}: {e}"));
    let mut set = SyntheticAgents::on_navmesh(DEMO_SPAWN, &npcs(), Navmesh::new(map));
    let legs: Vec<usize> = set.agents.iter().map(|a| a.legs.len()).collect();
    let (off, moving) = walk(&mut set);
    println!(
        "map {DEMO_MAP}: legs per agent {legs:?}; {moving} frames moving; {} off-mesh rows, first {:?}",
        off.len(),
        off.first()
    );
    assert!(off.is_empty(), "off the mesh: {:?}", off.first());
    assert!(moving > 0, "the agents walk");
    assert!(
        legs.iter().any(|&n| n > 2),
        "some way needs more than one leg: {legs:?}"
    );
    assert_eq!(set.refused(), 0);
    assert_eq!(set.stalls(), 0);
}
