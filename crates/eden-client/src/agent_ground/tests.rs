//! Agents on a prop plane stand on the prop.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    reason = "tests"
)]

use eden_pathing::navmesh::Navmesh;
use eden_pathing::{MapPoint, PathMap};

use crate::map_content::geometry::MapLoader;

use super::AgentGround;

/// The demo map (`ui_flow::DEFAULT_MAP`) and its bridge's path plane.
const DEMO_MAP: u32 = 214_476;
const BRIDGE_PLANE: u32 = 12;

fn retail() -> Option<(PathMap, crate::pick::MapPick)> {
    let dat = crate::retail_dat::game_dat()?;
    let maps = MapLoader::open_legacy_archive(std::path::Path::new(&dat)).expect("Gw.dat opens");
    let path = maps.path_map(DEMO_MAP).expect("a navmesh");
    let pick = maps.pick(DEMO_MAP).expect("a pick");
    Some((path, pick))
}

/// An offline map: flat terrain at `z = 100` and a 200 × 200 deck at `z = 40`
/// (up is −Z: the deck is 60 higher) centred on (1000, 1000), bound to path
/// plane 2. The deck's shape is `pick::tests::deck`'s (private there).
fn offline_deck() -> crate::pick::MapPick {
    use eden_assets::model::collision::CollisionGeoset;
    const RECT: [f32; 4] = [0.0, 0.0, 4096.0, 4096.0];
    const GRID: u32 = 33;
    let mut map = crate::pick::MapPick::new(RECT).with_terrain(
        vec![OFFLINE_TERRAIN; (GRID * GRID) as usize],
        GRID,
        GRID,
        RECT,
        false,
    );
    let model = map.add_model(vec![CollisionGeoset {
        indices: vec![0, 2, 1, 0, 3, 2],
        vertices: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
    }]);
    map.add_prop(
        OFFLINE_PROP,
        model,
        [OFFLINE_AT[0], OFFLINE_AT[1], OFFLINE_DECK],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        100.0,
    );
    map.bind_plane(OFFLINE_PROP, 0, OFFLINE_PLANE);
    map
}

const OFFLINE_TERRAIN: f32 = 100.0;
const OFFLINE_DECK: f32 = 40.0;
const OFFLINE_AT: [f32; 2] = [1000.0, 1000.0];
const OFFLINE_PROP: u32 = 5;
const OFFLINE_PLANE: u32 = 2;

/// Offline: through the world's `Altitude` seam, an agent on
/// the deck's plane stands on the deck and one at the same `x, y` on the
/// ground plane on the terrain — each one unit above (`alt − 1`).
///
/// Fails when `AgentGround` asks the ground plane: the deck agent stands on the
/// terrain.
#[test]
fn an_agent_on_a_prop_plane_stands_on_the_prop() {
    use crate::world::AgentId;
    let pick = offline_deck();
    let ground = AgentGround::new(&pick);
    let at = [OFFLINE_AT[0], OFFLINE_AT[1]];
    let w = world_with(&[(1, at, OFFLINE_PLANE), (2, at, 0)]);
    let snapshot = w.snapshot(&ground);
    let z = |id| snapshot.agent(AgentId(id)).and_then(|a| a.z);
    assert_eq!(
        z(1),
        Some(OFFLINE_DECK - super::AGENT_STAND_LIFT),
        "on the deck"
    );
    assert_eq!(
        z(2),
        Some(OFFLINE_TERRAIN - super::AGENT_STAND_LIFT),
        "on the terrain"
    );
}

/// With the model, the client's radius: `(R · scale) · 0.25`. Over the
/// deck's middle the answer is the deck's either way; past its edge by less
/// than the cylinder, the floor ray's cylinder still catches the deck.
///
/// Fails when `stand_height` drops the scale: the edge point falls through to
/// the terrain.
#[test]
fn stand_height_asks_with_the_scaled_model_cylinder() {
    let pick = offline_deck();
    let ground = AgentGround::new(&pick);
    let lift = super::AGENT_STAND_LIFT;
    let middle = MapPoint::new(OFFLINE_AT[0], OFFLINE_AT[1], OFFLINE_PLANE);
    assert_eq!(ground.stand_height(middle, 20.0, 1.0), OFFLINE_DECK - lift);
    // 10 past the deck's east edge (x = 1100): a cylinder of 20 · 4 · 0.25 =
    // 20 reaches it, the seam's 1.0 does not.
    let edge = MapPoint::new(OFFLINE_AT[0] + 110.0, OFFLINE_AT[1], OFFLINE_PLANE);
    assert_eq!(ground.stand_height(edge, 20.0, 4.0), OFFLINE_DECK - lift);
    assert_eq!(
        crate::world::Altitude::altitude(&ground, edge),
        Some(OFFLINE_TERRAIN - lift)
    );
}

/// The drawn agents with their models' radii: two agents 10 past the deck's
/// east edge on its plane. The one whose model is loaded (cylinder 20, drawn
/// at scale 4: radius 20) is re-stood on the deck; the one without keeps the
/// seam's terrain height.
///
/// Fails when `stand_frames` leaves the frames alone, or asks at scale 1
/// (radius 5): the first stays on the terrain.
#[test]
fn stand_frames_uses_each_agents_model_radius() {
    use crate::agent_model::{AgentKind, AgentKinds, frames_from};
    let pick = offline_deck();
    let ground = AgentGround::new(&pick);
    let lift = super::AGENT_STAND_LIFT;
    let edge = [OFFLINE_AT[0] + 110.0, OFFLINE_AT[1]];
    let w = world_with(&[(1, edge, OFFLINE_PLANE), (2, edge, OFFLINE_PLANE)]);
    let snapshot = w.snapshot(&ground);
    let mut kinds = AgentKinds::default();
    for id in [1, 2] {
        kinds.insert(
            spawn_model_id(id),
            AgentKind::Npc {
                model_file_id: 9000 + id,
            },
        );
    }
    let (mut frames, skipped) = frames_from(&snapshot, &kinds);
    assert_eq!((frames.len(), skipped), (2, 0));
    let terrain = OFFLINE_TERRAIN - lift;
    assert!(frames.iter().all(|f| f.placement.position[2] == terrain));
    frames[0].placement.scale = 4.0;
    ground.stand_frames(&snapshot, &mut frames, |frame| {
        (frame.agent_id == 1).then_some(20.0)
    });
    let z: Vec<f32> = frames.iter().map(|f| f.placement.position[2]).collect();
    assert_eq!(z, [OFFLINE_DECK - lift, terrain]);
}

/// The model id a spawned test agent carries.
const fn spawn_model_id(id: u32) -> u32 {
    0x2000_0000 | id
}

/// A view world with an agent standing still at each `(id, [x, y], plane)`.
fn world_with(agents: &[(u32, [f32; 2], u32)]) -> crate::world::World {
    use crate::world::{AgentId, Replica, Spawn, World, WorldEvent};
    let mut w = World::new(Replica::View);
    w.apply(WorldEvent::Connect { instance_ms: 1000 })
        .expect("connects");
    for &(id, [x, y], plane) in agents {
        w.apply(WorldEvent::Create(Spawn::standing(
            AgentId(id),
            spawn_model_id(id),
            MapPoint::new(x, y, plane),
        )))
        .expect("spawns");
    }
    w
}

/// A player clicked across the demo map's bridge walks onto plane 12 at the
/// bridge's west portal and is drawn **on the deck** all the way across (the
/// altitude query on the point's plane, `z = alt − 1`) — not at the river
/// terrain below.
///
/// Fails when `AgentGround` asks the ground plane (terrain only): the rows over
/// the deck stand ~450 units low.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn an_agent_crossing_the_bridge_stands_on_the_deck() {
    let Some((map, pick)) = retail() else { return };
    let ground = AgentGround::new(&pick);
    let player = crate::agent_model::AgentKind::Player {
        appearance: 0x10_0000,
        worn: Vec::new(),
    };
    // The player stands 400 west of the centre: (-7500, 14940), plane 0.
    let mut set = crate::agent_model::synthetic::SyntheticAgents::on_navmesh(
        [WEST_END[0] + CENTRE_OFFSET, WEST_END[1]],
        &[player],
        Navmesh::new(map),
    );
    let id = set.local_player().expect("a player");
    set.step(FRAME);
    let start = set.snapshot(&ground).agent(id).expect("the player").point;
    assert_eq!(
        (start.x, start.y, start.plane),
        (WEST_END[0], WEST_END[1], 0)
    );
    set.order_move(MapPoint::new(EAST_END[0], EAST_END[1], 0))
        .expect("an order");
    let (mut on_deck, mut high, mut reached) = (0_u32, 0_u32, false);
    for _ in 0..FRAMES {
        set.step(FRAME);
        let row = *set.snapshot(&ground).agent(id).expect("the player");
        let p = row.point;
        if p.x > DECK_X.0 && p.x < DECK_X.1 {
            on_deck += 1;
            assert_eq!(p.plane, BRIDGE_PLANE, "over the deck on its plane: {p:?}");
            let deck = pick.altitude(p, super::AGENT_ALTITUDE_RADIUS) - super::AGENT_STAND_LIFT;
            let river = pick.altitude(MapPoint::new(p.x, p.y, 0), super::AGENT_ALTITUDE_RADIUS);
            let z = row.z.expect("a height");
            assert_eq!(z, deck, "drawn on the deck at {p:?}");
            assert!(z < river, "the deck is above the terrain: {z} vs {river}");
            high += u32::from(z < river - DECK_ABOVE);
        }
        reached |= (p.x - EAST_END[0]).abs() < 1.0;
    }
    assert!(on_deck > 50, "the walk crossed the deck: {on_deck} frames");
    assert!(
        high > 20,
        "mid-span the deck is far above the river: {high} frames"
    );
    assert!(reached, "the player arrived east of the bridge");
}

/// The same bridge walked with the keyboard (forward, facing east): the
/// walk-and-slide legs cross the west portal onto plane 12 and the player is
/// drawn on the deck.
///
/// Fails, as above, when only the terrain is asked.
#[test]
#[ignore = "requires the real Gw.dat; EDEN_REQUIRE_GAME_DAT=1 makes a skip a failure"]
fn a_keyboard_walk_across_the_bridge_stands_on_the_deck() {
    let Some((map, pick)) = retail() else { return };
    let ground = AgentGround::new(&pick);
    let player = crate::agent_model::AgentKind::Player {
        appearance: 0x10_0000,
        worn: Vec::new(),
    };
    let mut set = crate::agent_model::synthetic::SyntheticAgents::on_navmesh(
        [WEST_END[0] + CENTRE_OFFSET, WEST_END[1]],
        &[player],
        Navmesh::new(map),
    );
    let id = set.local_player().expect("a player");
    set.set_walk_keys(
        crate::walk::WalkKeys {
            forward: true,
            ..crate::walk::WalkKeys::default()
        },
        None,
    );
    let mut on_deck = 0_u32;
    for _ in 0..FRAMES {
        set.step(FRAME);
        let row = *set.snapshot(&ground).agent(id).expect("the player");
        let p = row.point;
        if p.x > DECK_X.0 && p.x < DECK_X.1 {
            on_deck += 1;
            assert_eq!(p.plane, BRIDGE_PLANE, "over the deck on its plane: {p:?}");
            let deck = pick.altitude(p, super::AGENT_ALTITUDE_RADIUS) - super::AGENT_STAND_LIFT;
            assert_eq!(row.z, Some(deck), "drawn on the deck at {p:?}");
        }
    }
    assert!(on_deck > 50, "the walk crossed the deck: {on_deck} frames");
}

/// The bridge's ends (plane 0, either side of plane 12's portals at
/// x = −7317 and −5937), the strip strictly over the deck, and the walk.
const WEST_END: [f32; 2] = [-7500.0, 14940.0];
const EAST_END: [f32; 2] = [-5700.0, 14940.0];
const DECK_X: (f32, f32) = (-7300.0, -5950.0);
/// The synthetic set places a player 400 west of its centre.
const CENTRE_OFFSET: f32 = 400.0;
/// Mid-span the deck stands more than this above the river (about 450; the
/// banks rise toward the ends).
const DECK_ABOVE: f32 = 300.0;
const FRAME: f32 = 0.05;
const FRAMES: u32 = 200;
