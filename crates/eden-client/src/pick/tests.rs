//! The click, end to end on synthetic worlds: every expected value is worked
//! from the client's rules, not read back from the code.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures with exact expected values"
)]

use eden_assets::model::collision::{BoundingCylinder, CollisionGeoset, DEFAULT_CYLINDER};
use eden_compat::Mat3x4;
use eden_compat::pick::PickRay;
use eden_pathing::{MapPoint, StraightLine};

use super::{
    AgentTarget, ClickOutcome, GhostView, MapPick, Order, PickCamera, WALK_MARKER_MODEL, WalkClick,
    WalkTargetMarker,
};
use crate::agent_model::ghost::{DURATION_FOREVER, GhostList};
use crate::world::{AgentId, Bounds, OrderMoveOutcome, Replica, Spawn, World, WorldEvent};

/// The map rect: `[0, 3072)²`.
const RECT: [f32; 4] = [0.0, 0.0, 3072.0, 3072.0];

/// One chunk of flat ground at `z` over [`RECT`].
fn flat_map(z: f32) -> MapPick {
    MapPick::new(RECT).with_terrain(vec![z; 33 * 33], 33, 33, RECT, false)
}

/// [`flat_map`] at 100 with [`deck`] as prop `prop`, 200 wide, at
/// `(1000, 1000, z)`.
fn deck_map(prop: u32, z: f32) -> MapPick {
    let mut map = flat_map(100.0);
    let model = map.add_model(vec![deck()]);
    map.add_prop(prop, model, [1000.0, 1000.0, z], FORWARD, UP, 100.0);
    map
}

/// [`flat_map`] at 100 with a wall: columns 10..=12 (x = 960..1152) raised to
/// z = -1000.
fn walled_map() -> MapPick {
    let mut heights = vec![100.0; 33 * 33];
    for row in heights.as_chunks_mut::<33>().0 {
        row[10..13].fill(-1000.0);
    }
    MapPick::new(RECT).with_terrain(heights, 33, 33, RECT, false)
}

/// Straight down (`+z`) from 500 above.
fn down_at(x: f32, y: f32) -> PickRay {
    PickRay {
        origin: [x, y, -500.0],
        dir: [0.0, 0.0, 1.0],
    }
}

/// A 2 × 2 quad at model `z = 0`, wound for a downward ray.
fn deck() -> CollisionGeoset {
    CollisionGeoset {
        indices: vec![0, 2, 1, 0, 3, 2],
        vertices: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
    }
}

const FORWARD: [f32; 3] = [0.0, 1.0, 0.0];
const UP: [f32; 3] = [0.0, 0.0, -1.0];

/// A click with the agent view visible and no player of our own; the
/// marker's model is not loaded (its ghost has no sequence).
fn click(
    walk: &mut WalkClick,
    ghosts: &mut GhostList,
    ray: PickRay,
    map: &MapPick,
    agents: &[AgentTarget],
) -> ClickOutcome {
    let mut view = GhostView {
        ghosts,
        model: None,
        ui_visible: true,
    };
    walk.click(ray, map, agents, None, &mut view)
}

/// Where the marker's ghost stands, if it is up.
fn marker_at(walk: &WalkClick, ghosts: &GhostList) -> Option<[f32; 3]> {
    let id = walk.marker.ghost()?;
    Some(ghosts.get(id)?.position)
}

#[test]
fn a_click_on_flat_ground_walks_there_on_plane_zero_and_drops_hit_z() {
    let map = flat_map(100.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    let out = click(&mut walk, &mut ghosts, down_at(1000.0, 2000.0), &map, &[]);
    let ClickOutcome::Walk { dest, order } = out else {
        panic!("{out:?}");
    };
    assert_eq!(dest, MapPoint::new(1000.0, 2000.0, 0));
    assert_eq!(order, Order::Send);
    assert_eq!(walk.walk_target(), Some(dest));
}

/// The click's dedup and the walk's move-direction send share one last target:
/// a second click on the same point is a dedup, unless the walk sent in
/// between.
///
/// Fails when the click keeps a private last target: the third click is
/// deduped.
#[test]
fn a_click_after_the_walk_sent_is_compared_with_the_walks_target() {
    use crate::walk::LastWalk;
    let map = flat_map(100.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    let mut last = LastWalk::default();
    let mut shared = |walk: &mut WalkClick, last: &mut LastWalk| {
        let mut view = GhostView {
            ghosts: &mut ghosts,
            model: None,
            ui_visible: true,
        };
        match walk.click_shared(
            down_at(1000.0, 2000.0),
            &map,
            &[],
            &[],
            None,
            &mut view,
            last,
        ) {
            ClickOutcome::Walk { order, .. } => order,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(shared(&mut walk, &mut last), Order::Send);
    assert_eq!(shared(&mut walk, &mut last), Order::Deduped);
    // The keyboard walk sent: its target, plane −1.
    last = LastWalk {
        x: 1000.0,
        y: 2768.0,
        plane: LastWalk::DIRECTIONAL,
    };
    assert_eq!(shared(&mut walk, &mut last), Order::Send);
}

#[test]
fn a_bridge_deck_wins_with_its_path_plane() {
    let mut map = deck_map(5, 40.0);
    map.bind_plane(5, 0, 2);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    let out = click(&mut walk, &mut ghosts, down_at(1000.0, 1000.0), &map, &[]);
    assert_eq!(
        out,
        ClickOutcome::Walk {
            dest: MapPoint::new(1000.0, 1000.0, 2),
            order: Order::Send
        }
    );
    // Off the deck: the ground.
    let out = click(&mut walk, &mut ghosts, down_at(2000.0, 1000.0), &map, &[]);
    assert!(matches!(out, ClickOutcome::Walk { dest, .. } if dest.plane == 0));
    // A deck with no path plane lands on plane 0 (the path map lookup's miss).
    let unbound = deck_map(6, 40.0);
    let mut fresh = WalkClick::default();
    let out = click(
        &mut fresh,
        &mut ghosts,
        down_at(1000.0, 1000.0),
        &unbound,
        &[],
    );
    assert!(matches!(out, ClickOutcome::Walk { dest, .. } if dest.plane == 0));
}

#[test]
fn a_ray_that_hits_nothing_places_no_marker_and_records_nothing() {
    let map = flat_map(100.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    let up = PickRay {
        origin: [1000.0, 1000.0, -500.0],
        dir: [0.0, 0.0, -1.0],
    };
    assert_eq!(
        click(&mut walk, &mut ghosts, up, &map, &[]),
        ClickOutcome::Miss
    );
    assert!(walk.marker.ghost().is_none() && ghosts.is_empty());
    assert!(walk.walk_target().is_none());
}

/// A living character standing at `(x, y)` on ground `z`, 72 tall.
fn villager(id: u32, x: f32, y: f32, z: f32) -> AgentTarget {
    AgentTarget::living_character(id, [x, y, z], DEFAULT_CYLINDER, 1.0)
}

/// A horizontal ray along `+x` at height `z`, from `x = 0`.
fn level(y: f32, z: f32) -> PickRay {
    PickRay {
        origin: [0.0, y, z],
        dir: [1.0, 0.0, 0.0],
    }
}

#[test]
fn an_agent_under_the_cursor_ends_the_click_before_the_ground() {
    let map = flat_map(100.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    // Ground at 100, feet at 99, a 72-high band [99 − 57.6, 99 − 14.4].
    let agent = villager(42, 1500.0, 1000.0, 100.0);
    // A shallow ray: through the agent's band near x = 1464 (z ≈ 68), and
    // on to the ground only near x = 2100.
    let ray = PickRay {
        origin: [900.0, 1000.0, 40.0],
        dir: [0.998_752_3, 0.0, 0.049_937_6],
    };
    let mut other = GhostList::default();
    let ground_only = click(&mut WalkClick::default(), &mut other, ray, &map, &[]);
    assert!(
        matches!(ground_only, ClickOutcome::Walk { .. }),
        "{ground_only:?}"
    );
    assert_eq!(
        click(&mut walk, &mut ghosts, ray, &map, &[agent]),
        ClickOutcome::Agent(42)
    );
    assert!(ghosts.is_empty(), "no marker on an agent click");
    assert!(walk.walk_target().is_none());
}

/// A vertical quad in the plane `x = at`, `y` within `±half`, `z` from
/// `top` to `feet` (the game's up is −Z), both windings: one drawn part, posed by
/// the identity (world space), position + group per vertex.
fn standing_quad(at: f32, y: f32, half: f32, top: f32, feet: f32) -> super::model::PosedModel {
    grouped_quad([at, y, half, top, feet], 0, vec![IDENTITY])
}

/// The pose that leaves a part where it is.
const IDENTITY: Mat3x4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// [`standing_quad`]'s quad, `[at, y, half, top, feet]`, every vertex in
/// `group`, posed by `palette`.
fn grouped_quad(dims: [f32; 5], group: u32, palette: Vec<Mat3x4>) -> super::model::PosedModel {
    let (desc, vertices, indices) = quad_blocks(dims, group);
    super::model::PosedModel::from_part(desc, &vertices, &indices, palette).unwrap()
}

/// The quad's part blocks: its desc, vertex bytes and index bytes.
fn quad_blocks(
    [at, y, half, top, feet]: [f32; 5],
    group: u32,
) -> (eden_assets::model::MeshDesc, Vec<u8>, Vec<u8>) {
    use std::num::NonZeroU16;

    /// Position (12 bytes) then the group (4).
    const STRIDE: u16 = 16;
    const GROUP_AT: u16 = 12;
    let corners = [
        [at, y - half, feet],
        [at, y + half, feet],
        [at, y + half, top],
        [at, y - half, top],
    ];
    let mut vertices = Vec::new();
    for c in corners {
        for f in c {
            vertices.extend_from_slice(&f.to_le_bytes());
        }
        vertices.extend_from_slice(&group.to_le_bytes());
    }
    let tris: [u16; 12] = [0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2];
    let indices: Vec<u8> = tris.iter().flat_map(|i| i.to_le_bytes()).collect();
    let desc = eden_assets::model::MeshDesc {
        group_offset: NonZeroU16::new(GROUP_AT),
        ..eden_assets::model::MeshDesc::bare(4, NonZeroU16::new(STRIDE).unwrap(), 12)
    };
    (desc, vertices, indices)
}

/// A vertex is posed by its OWN group's matrix. The quad is built 200
/// aside, its vertices in group 1, whose matrix moves it back under the ray;
/// group 0's (the identity) leaves it aside.
#[test]
fn a_posed_vertex_takes_its_groups_matrix() {
    /// How far aside the quad is built.
    const ASIDE: f32 = 200.0;
    /// Past the quad: no clip.
    const T_MAX: f32 = 5000.0;
    let mut back = IDENTITY;
    back[1][3] = -ASIDE;
    let quad = [1500.0, 1000.0 + ASIDE, 10.0, 27.0, 99.0];
    let ray = level(1000.0, 35.0);
    let hit = grouped_quad(quad, 1, vec![IDENTITY, back]).cone_hit(ray.origin, ray.dir, T_MAX);
    assert!(
        hit.is_some_and(|t| (t - 1500.0).abs() < 1.0),
        "moved under the ray: {hit:?}"
    );
    let unmoved = grouped_quad(quad, 0, vec![IDENTITY, back]);
    assert_eq!(
        unmoved.cone_hit(ray.origin, ray.dir, T_MAX),
        None,
        "group 0 stays aside"
    );
}

/// The lazy fallback answers as the eager one and poses only
/// what the ray's cone touches, once per frame; a cylinder winner asks no
/// model. **Fails if** the prune drops a hit, a model the cone misses is
/// posed, the cache is not used, or a band hit still poses models.
#[test]
fn the_model_fallback_poses_only_what_the_cone_touches() {
    use super::model::{LazyPosed, PosedModel};
    use super::walk::{pick_agent, pick_agent_with};
    /// The hit, a near miss the cone touches, one far aside, one behind.
    const AT: [(f32, f32); 4] = [
        (1500.0, 1000.0),
        (1500.0, 1030.0),
        (1500.0, 1300.0),
        (-500.0, 1000.0),
    ];
    let map = flat_map(100.0);
    let agents: Vec<AgentTarget> = (1_u32..)
        .zip(AT)
        .map(|(id, (x, y))| villager(id, x, y, 100.0))
        .collect();
    let models: Vec<PosedModel> = AT
        .iter()
        .map(|&(x, y)| standing_quad(x, y, 10.0, 27.0, 99.0))
        .collect();
    let lazy: Vec<LazyPosed> = AT
        .iter()
        .map(|&(x, y)| LazyPosed::new(([x - 10.0, y - 10.0, 27.0], [x + 10.0, y + 10.0, 99.0])))
        .collect();
    // Above every band (level at z = 35): the models decide.
    let ray = level(1000.0, 35.0);
    let eager: Vec<Option<&PosedModel>> = models.iter().map(Some).collect();
    let expected = pick_agent(ray, &map, &agents, &eager, None);
    assert_eq!(expected, Some(1));
    let built = std::cell::Cell::new(0_u32);
    let hit = |i: usize, t_max: f32| {
        lazy[i].cone_hit(ray, t_max, || {
            built.set(built.get() + 1);
            Some(models[i].clone())
        })
    };
    assert_eq!(pick_agent_with(ray, &map, &agents, hit, None), expected);
    assert_eq!(built.get(), 2, "the hit and the near miss");
    let posed: Vec<bool> = lazy.iter().map(LazyPosed::is_built).collect();
    assert_eq!(posed, [true, true, false, false]);
    assert_eq!(pick_agent_with(ray, &map, &agents, hit, None), expected);
    assert_eq!(built.get(), 2, "the frame's cache");
    // Through the first agent's band: no model is asked.
    let asked = std::cell::Cell::new(0_u32);
    let answer = pick_agent_with(
        level(1000.0, 70.0),
        &map,
        &agents,
        |_, _| {
            asked.set(asked.get() + 1);
            None
        },
        None,
    );
    assert_eq!((answer, asked.get()), (Some(1), 0));
}

/// A part whose indices are not 16-bit is left out, never read as pairs of
/// `u16`s.
#[test]
fn a_part_with_another_index_width_is_left_out() {
    /// A 32-bit index buffer's width.
    const WIDE: u8 = 4;
    let (mut desc, vertices, indices) = quad_blocks([1500.0, 1000.0, 10.0, 27.0, 99.0], 0);
    desc.index_width = WIDE;
    let part = super::model::PosedModel::from_part(desc, &vertices, &indices, vec![IDENTITY]);
    assert!(part.is_none());
}

/// A click on the head is above the cylinder's band (`[0.2h, 0.8h]`); the
/// drawn mesh is tested then and picks the agent. Without the model, the
/// click walks on.
#[test]
fn a_click_on_the_head_picks_the_agent_by_its_model() {
    let map = flat_map(100.0);
    let agent = villager(42, 1500.0, 1000.0, 100.0);
    // Feet at 99, 72 tall: the head reaches z = 27; the band ends at 41.4.
    let body = standing_quad(1500.0, 1000.0, 10.0, 27.0, 99.0);
    // Level at z = 35: the head, above the band.
    let ray = level(1000.0, 35.0);
    let mut ghosts = GhostList::default();
    let band_only = click(&mut WalkClick::default(), &mut ghosts, ray, &map, &[agent]);
    assert!(
        !matches!(band_only, ClickOutcome::Agent(_)),
        "the band alone misses the head: {band_only:?}"
    );
    let mut view = GhostView {
        ghosts: &mut ghosts,
        model: None,
        ui_visible: true,
    };
    let out =
        WalkClick::default().click_models(ray, &map, &[agent], &[Some(&body)], None, &mut view);
    assert_eq!(out, ClickOutcome::Agent(42));
    // A model that is not under the ray changes nothing.
    let aside = standing_quad(1500.0, 1200.0, 10.0, 27.0, 99.0);
    let out =
        WalkClick::default().click_models(ray, &map, &[agent], &[Some(&aside)], None, &mut view);
    assert!(!matches!(out, ClickOutcome::Agent(_)), "{out:?}");
    // Behind a wall: the terrain-clipped ray ends before the model, which is
    // measured within it.
    let walled = walled_map();
    let out =
        WalkClick::default().click_models(ray, &walled, &[agent], &[Some(&body)], None, &mut view);
    assert!(
        !matches!(out, ClickOutcome::Agent(_)),
        "behind the wall: {out:?}"
    );
}

#[test]
fn the_agent_ray_is_clipped_by_the_terrain() {
    let walled = walled_map();
    let open = flat_map(100.0);
    let behind = villager(7, 2000.0, 1000.0, 100.0);
    let mut ghosts = GhostList::default();
    // Level at z = 60: through the villager's band [41.4, 84.6].
    let ray = level(1000.0, 60.0);
    let seen = click(
        &mut WalkClick::default(),
        &mut ghosts,
        ray,
        &open,
        &[behind],
    );
    assert_eq!(seen, ClickOutcome::Agent(7), "in the open");
    let out = click(
        &mut WalkClick::default(),
        &mut ghosts,
        ray,
        &walled,
        &[behind],
    );
    assert!(
        matches!(out, ClickOutcome::Walk { dest, .. } if dest.x < 960.0),
        "the wall's face: {out:?}"
    );
}

#[test]
fn a_second_click_on_the_same_point_is_deduped_but_still_places_a_marker() {
    let map = flat_map(100.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    click(&mut walk, &mut ghosts, down_at(1000.0, 1000.0), &map, &[]);
    let first = walk.marker.ghost();
    let out = click(&mut walk, &mut ghosts, down_at(1000.0, 1000.0), &map, &[]);
    assert!(matches!(
        out,
        ClickOutcome::Walk {
            order: Order::Deduped,
            ..
        }
    ));
    assert_ne!(walk.marker.ghost(), first, "a new marker");
    assert_eq!(ghosts.len(), 1, "the old one was destroyed first");
}

/// The local player, standing at `at` in a view world bounded by `rect`.
fn world_with_player(rect: [f32; 4], at: MapPoint) -> World {
    let [x0, y0, x1, y1] = rect;
    let mut world = World::with_bounds(Replica::View, Bounds { x0, y0, x1, y1 });
    world
        .apply(WorldEvent::Connect { instance_ms: 1000 })
        .unwrap();
    world
        .apply(WorldEvent::Create(Spawn::standing(PLAYER, 0x3000_0001, at)))
        .unwrap();
    world.set_local_player(PLAYER);
    world
}

const PLAYER: AgentId = AgentId(1);

/// The seam: a walk click's [`Order::Send`] is `World::order_move`, whose
/// map-rect gate drops a hit outside the rect (half-open: `x1`
/// itself is outside) after the marker and the dedup have run.
#[test]
fn a_hit_outside_the_map_rect_places_the_marker_and_the_world_drops_the_order() {
    // The map rect is smaller than the terrain.
    let small = [0.0, 0.0, 1000.0, 1000.0];
    let map = MapPick::new(small).with_terrain(vec![100.0; 33 * 33], 33, 33, RECT, false);
    let mut world = world_with_player(small, MapPoint::new(500.0, 500.0, 0));
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    let mut order = |walk: &mut WalkClick, ghosts: &mut GhostList, x: f32, y: f32| {
        let out = click(walk, ghosts, down_at(x, y), &map, &[]);
        let ClickOutcome::Walk { dest, order } = out else {
            panic!("{out:?}");
        };
        (order == Order::Send).then(|| world.order_move(dest, &StraightLine).unwrap())
    };
    let outside = order(&mut walk, &mut ghosts, 2000.0, 500.0).expect("the dedup lets it through");
    assert_eq!(outside.outcome, OrderMoveOutcome::OutsideMap);
    assert!(outside.send.is_none(), "dropped silently");
    assert!(
        marker_at(&walk, &ghosts).is_some(),
        "the marker is placed first"
    );
    // The dedup stored it all the same: the same point again is a duplicate.
    assert!(order(&mut walk, &mut ghosts, 2000.0, 500.0).is_none());
    let edge = order(&mut walk, &mut ghosts, 1000.0, 500.0).expect("a new point");
    assert_eq!(edge.outcome, OrderMoveOutcome::OutsideMap, "x1 is outside");
    // Inside: the prediction walks the player and the order is to be sent.
    let inside = order(&mut walk, &mut ghosts, 800.0, 500.0).expect("a new point");
    assert_eq!(inside.outcome, OrderMoveOutcome::Moving { legs: 1 });
    assert_eq!(
        inside.send.map(|s| s.point),
        Some(MapPoint::new(800.0, 500.0, 0))
    );
    assert!(world.is_client_controlled(PLAYER));
}

/// On a prop plane the marker stands on the deck when the deck is higher
/// than the ground, and on the ground when it is not (the altitude's
/// `client_min`; up is −Z).
#[test]
fn the_marker_stands_on_a_bridge_deck_on_its_plane() {
    let mut map = deck_map(5, 40.0);
    map.bind_plane(5, 0, 2);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    click(&mut walk, &mut ghosts, down_at(1000.0, 1000.0), &map, &[]);
    assert_eq!(marker_at(&walk, &ghosts), Some([1000.0, 1000.0, 40.0]));
    // Asked directly: plane 2 off the deck is the ground; plane 0 is the
    // ground; an unbound plane is the ground.
    assert_eq!(map.altitude(MapPoint::new(1500.0, 1000.0, 2), 1.0), 100.0);
    assert_eq!(map.altitude(MapPoint::new(1000.0, 1000.0, 0), 1.0), 100.0);
    assert_eq!(map.altitude(MapPoint::new(1000.0, 1000.0, 9), 1.0), 100.0);
    // A deck below the ground loses to it.
    let mut sunk = deck_map(5, 150.0);
    sunk.bind_plane(5, 0, 2);
    assert_eq!(sunk.altitude(MapPoint::new(1000.0, 1000.0, 2), 1.0), 100.0);
}

/// The terrain's rect hangs from the map rect's NORTH edge,
/// so a grid shorter than the map rect leaves the south strip uncovered.
#[test]
fn the_terrain_rect_is_anchored_at_the_north_edge_not_the_south() {
    // Map rect 0..4000 × 0..5000; a 32 × 32-cell grid covers 3072 × 3072.
    let rect = super::load::terrain_rect([0.0, 0.0, 4000.0, 5000.0], 32, 32);
    assert_eq!(rect, [0.0, 5000.0 - 3072.0, 3072.0, 5000.0]);
}

/// The altitude clamps a point outside the map rect one unit inside
/// it before the terrain is asked; the terrain alone would miss there.
#[test]
fn an_altitude_outside_the_map_rect_is_clamped_onto_the_ground() {
    let map = flat_map(100.0);
    assert_eq!(map.altitude(MapPoint::new(5000.0, 1000.0, 0), 1.0), 100.0);
    // No terrain at all: a miss is 0.
    assert_eq!(
        MapPick::new(RECT).altitude(MapPoint::new(10.0, 10.0, 0), 1.0),
        0.0
    );
}

/// `altitude_known` tells a miss's `0` from a real height: a
/// terrain miss is `None` unless a bridge deck on the point's plane answers;
/// a terrain at 0 is known. **Fails if** the miss reads as `Some(0.0)`.
#[test]
fn altitude_known_tells_a_miss_from_a_height_of_zero() {
    let none = MapPick::new(RECT);
    assert_eq!(none.altitude_known(MapPoint::new(10.0, 10.0, 0), 1.0), None);
    assert_eq!(
        flat_map(0.0).altitude_known(MapPoint::new(10.0, 10.0, 0), 1.0),
        Some(0.0)
    );
    assert_eq!(
        flat_map(100.0).altitude_known(MapPoint::new(1000.0, 1000.0, 2), 1.0),
        Some(100.0),
        "an unbound plane is the ground"
    );
    // No terrain, a deck on plane 2: known on the deck, not beside it.
    let mut deck_only = MapPick::new(RECT);
    let model = deck_only.add_model(vec![deck()]);
    deck_only.add_prop(5, model, [1000.0, 1000.0, -40.0], FORWARD, UP, 100.0);
    deck_only.bind_plane(5, 0, 2);
    assert_eq!(
        deck_only.altitude_known(MapPoint::new(1000.0, 1000.0, 2), 1.0),
        Some(-40.0)
    );
    assert_eq!(
        deck_only.altitude_known(MapPoint::new(1000.0, 1000.0, 0), 1.0),
        None
    );
    assert_eq!(
        deck_only.altitude_known(MapPoint::new(2500.0, 1000.0, 2), 1.0),
        None
    );
}

/// The walk-target selection: the old ghost is destroyed, a new one created
/// at `[x, y, altitude(hit, 1.0)]` playing its sequence once.
#[test]
fn the_marker_replaces_the_old_ghost_and_stands_on_the_queried_altitude() {
    let mut ghosts = GhostList::default();
    let mut marker = WalkTargetMarker::default();
    let pick = |marker: &mut WalkTargetMarker,
                ghosts: &mut GhostList,
                hit,
                alt: fn(MapPoint, f32) -> f32| {
        let mut view = GhostView {
            ghosts,
            model: None,
            ui_visible: true,
        };
        marker.on_walk_pick(hit, alt, &mut view);
    };
    pick(
        &mut marker,
        &mut ghosts,
        MapPoint::new(10.0, 20.0, 0),
        |_, _| 5.0,
    );
    let first = marker.ghost().unwrap();
    pick(
        &mut marker,
        &mut ghosts,
        MapPoint::new(30.0, 40.0, 0),
        |_, _| 5.0,
    );
    let second = marker.ghost().unwrap();
    assert_ne!(second, first);
    assert!(ghosts.get(first).is_none(), "destroyed, not left to expire");
    let ghost = ghosts.get(second).unwrap();
    assert_eq!(ghost.position, [30.0, 40.0, 5.0]);
    assert_eq!(ghost.model_file_id, WALK_MARKER_MODEL);
    // The radius the altitude is asked at is 1.0.
    pick(
        &mut marker,
        &mut ghosts,
        MapPoint::new(10.0, 20.0, 0),
        |_, r| {
            if r == 1.0 { 7.0 } else { 0.0 }
        },
    );
    assert_eq!(
        ghosts.get(marker.ghost().unwrap()).unwrap().position[2],
        7.0
    );
}

#[test]
fn a_hidden_ui_clears_the_marker_and_places_none() {
    let mut ghosts = GhostList::default();
    let mut marker = WalkTargetMarker::default();
    for ui_visible in [true, false] {
        let mut view = GhostView {
            ghosts: &mut ghosts,
            model: None,
            ui_visible,
        };
        marker.on_walk_pick(MapPoint::new(1.0, 2.0, 0), |_, _| 0.0, &mut view);
    }
    assert!(marker.ghost().is_none() && ghosts.is_empty());
}

/// The destroy trigger empties the slot — for the marker's own ghost only —
/// and nothing else does.
#[test]
fn the_destroy_trigger_empties_the_slot_for_its_own_ghost_only() {
    let mut ghosts = GhostList::default();
    let other = ghosts.create(1, [0.0; 3], DURATION_FOREVER, None, 0.0);
    let mut marker = WalkTargetMarker::default();
    let mut view = GhostView {
        ghosts: &mut ghosts,
        model: None,
        ui_visible: true,
    };
    marker.on_walk_pick(MapPoint::new(1.0, 2.0, 0), |_, _| 0.0, &mut view);
    let mine = marker.ghost().unwrap();
    marker.on_destroyed(other);
    assert_eq!(marker.ghost(), Some(mine), "another ghost's trigger");
    // No model: a length of 0, so the next frame fires it, and the frame
    // (`WalkTargetMarker::advance`, the viewer's) takes it.
    marker.advance(&mut ghosts, 0.0, |_| 0.0);
    assert!(ghosts.get(mine).is_none());
    assert!(
        marker.ghost().is_none(),
        "the target destroy emptied the slot"
    );
    assert_eq!(ghosts.len(), 1, "the forever ghost stays");
}

/// **the walk marker's ghost keeps its particles' tail**: its destroy start
/// empties the slot (a new pick may place another) and stops its emitters; the
/// ghost itself lives the tail the scene gave, then goes. Fails if the ghost
/// vanishes with its particles at the start, or the slot keeps it.
#[test]
fn the_walk_marker_ghost_lives_out_its_particles_tail() {
    let mut ghosts = GhostList::default();
    let mut marker = WalkTargetMarker::default();
    let mut view = GhostView {
        ghosts: &mut ghosts,
        model: None,
        ui_visible: true,
    };
    marker.on_walk_pick(MapPoint::new(1.0, 2.0, 0), |_, _| 0.0, &mut view);
    let mine = marker.ghost().unwrap();
    let mut stopped = Vec::new();
    marker.advance(&mut ghosts, 0.0, |id| {
        stopped.push(id);
        0.8
    });
    assert_eq!(stopped, [mine], "its emitters stopped");
    assert!(
        marker.ghost().is_none(),
        "the target destroy emptied the slot"
    );
    assert!(ghosts.get(mine).is_some(), "its particles fade");
    marker.advance(&mut ghosts, 0.799, |_| 1.0);
    assert!(ghosts.get(mine).is_some(), "before the tail's end");
    marker.advance(&mut ghosts, 0.001, |_| 1.0);
    assert!(ghosts.get(mine).is_none(), "the tail ended");
}

#[test]
fn the_marker_uses_the_terrain_altitude_not_the_hit_z() {
    // Ground at 100; the deck at 40 is what the ray hits, on plane 0 (no
    // binding): the marker stands on the terrain's altitude at that point.
    let map = deck_map(5, 40.0);
    let (mut walk, mut ghosts) = (WalkClick::default(), GhostList::default());
    click(&mut walk, &mut ghosts, down_at(1000.0, 1000.0), &map, &[]);
    assert_eq!(marker_at(&walk, &ghosts).unwrap()[2], 100.0);
}

#[test]
fn the_camera_ray_starts_in_front_of_the_eye_and_the_top_row_looks_up() {
    let camera = PickCamera {
        eye: [0.0, -1000.0, -500.0],
        target: [0.0, 0.0, -500.0],
        up: [0.0, 0.0, -1.0],
        fov_y_radians: 1.0,
        aspect: 1.5,
        far: 48_000.0,
    };
    let centre = camera.ray([0.0, 0.0]).unwrap();
    // The near point: far / 1024 along the view.
    assert!(
        (centre.origin[1] - (-1000.0 + 46.875)).abs() < 1e-2,
        "{:?}",
        centre.origin
    );
    // The table inverse square root is good to a few parts in a thousand.
    assert!((centre.dir[1] - 1.0).abs() < 1e-2, "{:?}", centre.dir);
    assert_eq!([centre.dir[0], centre.dir[2]], [0.0, 0.0]);
    let top = camera.ray([0.0, 1.0]).unwrap();
    assert!(top.dir[2] < 0.0, "up is -Z: {:?}", top.dir);
    let right = camera.ray([1.0, 0.0]).unwrap();
    // Looking along +y with -Z up, screen right is +x.
    assert!(right.dir[0] > 0.0, "{:?}", right.dir);
}

#[test]
fn the_pick_cylinder_is_scaled_and_lifted_one_unit_off_the_ground() {
    let target = AgentTarget::living_character(
        1,
        [0.0, 0.0, 100.0],
        BoundingCylinder {
            radius: 20.0,
            top: 80.0,
            bottom: 10.0,
        },
        2.0,
    );
    let c = target.candidate.cylinder;
    assert_eq!((c.radius, c.height, c.z), (40.0, 140.0, 99.0));
}

/// On real models from Eden's container: level rays on a 4-unit grid through
/// two NPCs and a player, at rest and at the middle of their first three
/// sequences. Every band hit picks with the model too, and the model fallback
/// picks more than twice the band's rays — the posed silhouette, head and feet
/// included.
///
/// ```text
/// cargo test -p eden-client --lib -- --ignored --nocapture a_real_agent_picks_by_its_silhouette
/// ```
#[test]
#[ignore = "needs Eden's container at %LOCALAPPDATA%\\Eden\\eden.container"]
fn a_real_agent_picks_by_its_silhouette() {
    use crate::agent_model::{AgentKind as Kind, Placement};
    /// The grid: rows down from the feet, columns across, its step.
    const ROWS: u8 = 40;
    const COLUMNS: u8 = 30;
    const STEP: f32 = 4.0;
    /// The ground (feet one unit up, `FEET_OFFSET`).
    const GROUND: f32 = 100.0;
    const AT: [f32; 3] = [1500.0, 1000.0, GROUND];
    /// The sequences sampled after the rest pose.
    const SEQUENCES: u32 = 3;
    let loader = match crate::agent_model::AgentLoader::open_container_then_legacy(None, None) {
        Ok(loader) => loader,
        Err(error) => {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and the container: {error:?}"
            );
            println!("SKIPPED -- NOT A PASS: the container will not open: {error:?}");
            return;
        }
    };
    let map = flat_map(GROUND);
    let npcs = &crate::agent_model::synthetic::DEFAULT_NPC_MODELS[..2];
    let kinds = npcs
        .iter()
        .map(|&model_file_id| Kind::Npc { model_file_id })
        .chain([Kind::Player {
            appearance: crate::PREGAME_APPEARANCE_WORD,
            worn: Vec::new(),
        }]);
    for kind in kinds {
        let model = loader.load(&kind).unwrap();
        let placement = Placement {
            position: AT,
            facing: [1.0, 0.0],
            scale: 1.0,
        };
        let skeleton = model.skeleton().unwrap();
        let mids = (0..SEQUENCES)
            .filter_map(|s| skeleton.sequence(s))
            .map(|seq| Some(seq.start() + seq.duration_ticks().div_euclid(2)));
        let target = AgentTarget::living_character(42, AT, model.pick_cylinder(), 1.0);
        for tick in std::iter::once(None).chain(mids) {
            let posed =
                super::model::PosedModel::new(&model, &model.pose_at_tick(tick, &placement));
            let (mut band, mut with_model) = (0_u32, 0_u32);
            for row in 0..ROWS {
                for column in 0..COLUMNS {
                    let z = GROUND - STEP * f32::from(row);
                    let y = AT[1] + STEP * (f32::from(column) - f32::from(COLUMNS) * 0.5);
                    let ray = level(y, z);
                    let by_band = super::walk::pick_agent(ray, &map, &[target], &[None], None);
                    let by_model =
                        super::walk::pick_agent(ray, &map, &[target], &[Some(&posed)], None);
                    assert!(by_band.is_none() || by_model.is_some(), "{kind:?} {tick:?}");
                    band += u32::from(by_band.is_some());
                    with_model += u32::from(by_model.is_some());
                }
            }
            println!("{kind:?} tick {tick:?}: band {band}, with the model {with_model}");
            assert!(band > 0 && with_model > 2 * band, "{kind:?} {tick:?}");
        }
    }
}

/// **The marker receives no sun shadow by its material**: every part's one
/// stage is `SELECTARG1(TEXTURE)` in colour and alpha, so `DIFFUSE` — the
/// only way Eden's sun shadow reaches a colour — is never read.
/// The client's ghost receives none either, so no
/// receive switch is needed for 9097; one that read `DIFFUSE` would.
#[test]
#[ignore = "needs Eden's container at %LOCALAPPDATA%\\Eden\\eden.container"]
fn the_marker_material_never_reads_diffuse_so_no_shadow_reaches_it() {
    use crate::part_stages::PartArg;
    /// `D3DTOP_SELECTARG1`.
    const SELECT_ARG1: u32 = 2;
    let loader = crate::agent_model::AgentLoader::open_container_then_legacy(None, None).unwrap();
    let model = loader
        .load(&crate::agent_model::AgentKind::Npc {
            model_file_id: WALK_MARKER_MODEL,
        })
        .unwrap();
    for i in 0..model.len() {
        let stages = model.part_stages(i, false).unwrap().unwrap();
        for stage in &stages.stages {
            for channel in [stage.colour, stage.alpha] {
                assert_eq!(channel.d3d_op, SELECT_ARG1, "part {i}");
                assert_eq!(channel.arg1.source, PartArg::Texture, "part {i}");
            }
        }
    }
}

/// The walk-target marker, from Eden's container
/// (read-only, converted, no socket): 9097 loads with 3 parts, one sequence
/// of 0.7333 s and texture 31186, and its ghost lives exactly that long.
#[test]
#[ignore = "needs Eden's container at %LOCALAPPDATA%\\Eden\\eden.container"]
fn the_marker_model_loads_from_the_container_and_its_ghost_lives_its_sequence() {
    let loader = crate::agent_model::AgentLoader::open_container_then_legacy(None, None).unwrap();
    let model = loader
        .load(&crate::agent_model::AgentKind::Npc {
            model_file_id: WALK_MARKER_MODEL,
        })
        .unwrap();
    assert_eq!(model.len(), 3);
    let seconds = model.sequence_seconds(0).unwrap();
    assert!((seconds - 0.73333).abs() < 1e-4, "{seconds}");
    assert!(model.sequence_seconds(1).is_none(), "one sequence");
    assert!(model.textures().iter().any(|t| t.file_id() == 31_186));
    let mut ghosts = GhostList::default();
    let mut marker = WalkTargetMarker::default();
    let mut view = GhostView {
        ghosts: &mut ghosts,
        model: Some(&model),
        ui_visible: true,
    };
    marker.on_walk_pick(MapPoint::new(0.0, 0.0, 0), |_, _| 0.0, &mut view);
    let id = marker.ghost().unwrap();
    assert_eq!(
        ghosts.get(id).unwrap().tick(),
        Some(0),
        "playing from its start"
    );
    assert!(
        ghosts.advance(seconds - 0.001).is_empty(),
        "just before the end"
    );
    assert_eq!(ghosts.advance(0.001), vec![id], "at the end");
}

/// A ground item's target takes the item agent's bounds (radius × 1.5, height
/// at least 25) and a gadget the base agent's; a living character keeps the
/// band. Fails when `for_kind` keeps `CharAlive` for an item.
#[test]
fn an_item_target_takes_the_item_bounds() {
    use crate::world::AgentKind;
    use eden_compat::pick::agent::Bounds;
    let cyl = BoundingCylinder {
        radius: 4.0,
        top: 6.0,
        bottom: 0.0,
    };
    let t = |kind| {
        super::walk::AgentTarget::living_character(1, [0.0, 0.0, 0.0], cyl, 1.0)
            .for_kind(kind)
            .candidate
            .cylinder
            .bounds
    };
    assert_eq!(t(AgentKind::Item), Bounds::Item);
    assert_eq!(t(AgentKind::Gadget(2)), Bounds::Base);
    assert_eq!(t(AgentKind::Living), Bounds::CharAlive);
}
