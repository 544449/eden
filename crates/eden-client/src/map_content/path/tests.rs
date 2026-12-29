//! The pick and the navmesh bind the same records, and the one place the
//! running views choose between the navmesh and the straight line.

#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "tests: exact rects and points"
)]

use eden_assets::map::{ChunkTag, MapChunks, WorldRect};
use eden_pathing::MapPoint;
use eden_pathing::navmesh::{Navmesh, NavmeshError, path_chunk, path_map_from_container};
use eden_pathing::testing::{bound_path, container, empty_path, parameters, path_id, tag_id};

use super::{advance_view_on, apply_on};
use crate::world::{AgentId, Replica, Spawn, World, WorldEvent};

/// The navmesh, the pick's plane bindings and the retail smoke (which calls
/// [`path_chunk`] itself) take the same record. Chosen against a fall back: an
/// earlier record that decodes and binds a plane, then a last record that does
/// not decode — all three then have nothing, where a fall back would hand the
/// pick the earlier record's binding. The control is the same container with a
/// good last record: all three bind it.
///
/// Fails if `MapPick::load` takes `filter_map(parse.ok).last`: the pick binds
/// the earlier record's plane.
#[test]
fn a_bad_last_path_record_is_no_record_for_the_navmesh_and_the_pick_alike() {
    use crate::geometry::tests::FakeSource;
    use crate::pick::MapPick;

    const FILE: u32 = 0x1234;
    let params = parameters(WorldRect {
        min_x: -100.0,
        min_y: -100.0,
        max_x: 100.0,
        max_y: 100.0,
    });
    let earlier = bound_path(1);
    let load = |last: &[u8]| {
        let bytes = container(&[
            (tag_id(ChunkTag::MapParameters), &params[..]),
            (path_id(0), &earlier[..]),
            (path_id(0), last),
        ]);
        let chunks = MapChunks::parse(&bytes).expect("a container");
        let selected = path_chunk(&chunks).map(|chunk| chunk.sequence);
        let navmesh = path_map_from_container(&bytes).map(|map| map.chunk().sequence);
        let source = FakeSource::default().with(FILE, bytes.clone());
        let pick = MapPick::load(&source, FILE, None).expect("a pick");
        (selected, navmesh, pick.stats().planes)
    };

    let (selected, navmesh, planes) = load(&bound_path(2));
    assert_eq!(selected.expect("the last record"), 2);
    assert_eq!(navmesh.expect("a navmesh"), 2);
    assert_eq!(
        planes, 1,
        "the control: the pick binds the good last record"
    );

    let (selected, navmesh, planes) = load(&[0xff; 3]);
    assert!(
        matches!(selected, Err(NavmeshError::Decode(_))),
        "{selected:?}"
    );
    assert!(
        matches!(navmesh, Err(NavmeshError::Decode(_))),
        "{navmesh:?}"
    );
    assert_eq!(planes, 0, "the pick fell back to the earlier record");
}

/// The Map Parameters sibling of the test above: the navmesh's rect and the
/// pick's map rect come from one record. Two records that both decode, with
/// different rects, tell first from last: both take the last. A last record
/// that will not decode is no record for either: the navmesh has no rect and
/// the pick refuses the map, where a fall back would hand both the earlier
/// rect.
///
/// Fails if `MapPick::load` takes `find_map(parse.ok)`: the pick's rect is the
/// first record's.
#[test]
fn the_navmesh_and_the_pick_take_the_same_map_parameters_record() {
    use crate::geometry::tests::FakeSource;
    use crate::pick::MapPick;

    const FILE: u32 = 0x1234;
    let rect = |half: f32| WorldRect {
        min_x: -half,
        min_y: -half,
        max_x: half,
        max_y: half,
    };
    let (first, last) = (parameters(rect(100.0)), parameters(rect(200.0)));
    let path = empty_path(1);
    let load = |last: &[u8]| {
        let bytes = container(&[
            (tag_id(ChunkTag::MapParameters), &first[..]),
            (path_id(0), &path[..]),
            (tag_id(ChunkTag::MapParameters), last),
        ]);
        let navmesh = path_map_from_container(&bytes).expect("a navmesh").rect();
        let source = FakeSource::default().with(FILE, bytes.clone());
        let pick = MapPick::load(&source, FILE, None).map(|pick| pick.map_rect());
        (navmesh, pick)
    };

    let (navmesh, pick) = load(&last);
    assert_eq!(navmesh, Some(rect(200.0)));
    assert_eq!(
        pick,
        Ok([-200.0, -200.0, 200.0, 200.0]),
        "the pick took the first record"
    );

    let (navmesh, pick) = load(&[0xff; 3]);
    assert_eq!(navmesh, None, "the navmesh fell back to the first record");
    assert_eq!(
        pick,
        Err("no map parameters"),
        "the pick fell back to the first record"
    );
}

/// The running views' choice: across a
/// wall 10 units wide, a drawn copy 20 units from its server copy in a
/// straight line but over 25 round the wall is placed back through the
/// navmesh, and left alone without one. `SyntheticAgents` and the flow's
/// `WorldFeed` both route through `apply_on`/`advance_view_on`.
///
/// Fails if `advance_view_on` ignores the navmesh: no snap.
#[test]
fn the_navmesh_changes_the_playbacks_answer() {
    use eden_pathing::testing::{map, plane, rect};
    let walled = || {
        Navmesh::new(map(vec![plane(
            &[
                rect(0.0, 300.0, 0.0, 100.0),
                rect(0.0, 100.0, 100.0, 200.0),
                rect(110.0, 300.0, 100.0, 200.0),
                rect(0.0, 300.0, 200.0, 300.0),
            ],
            &[],
        )]))
    };
    let run = |navmesh: Option<&Navmesh>| {
        let mut w = World::new(Replica::View);
        let agent = AgentId(3);
        for event in [
            WorldEvent::Connect { instance_ms: 1000 },
            WorldEvent::Create(Spawn::standing(
                agent,
                0x2000_0003,
                MapPoint::new(95.0, 150.0, 0),
            )),
            // 20 units east, across the wall: the server copy arrives at 1069.
            WorldEvent::UpdateMovePath {
                agent,
                dest: MapPoint::new(115.0, 150.0, 0),
                plane: 0,
            },
            WorldEvent::Advance { delta_ms: 100 },
        ] {
            apply_on(&mut w, navmesh, event).expect("applies");
        }
        advance_view_on(&mut w, navmesh, 0).expect("a frame");
        (w.stats().playback_snaps, w.motion(agent).map(|m| m.point))
    };
    let nav = walled();
    let (snaps, at) = run(Some(&nav));
    assert_eq!(snaps, 1);
    assert_eq!(at, Some(MapPoint::new(115.0, 150.0, 0)));
    assert_eq!(run(None).0, 0, "the straight line does not snap");
}

/// `apply_on`'s navmesh arm: a client-controlled player walks
/// north beside a 1000-unit wall; 1.2 s later its server copy steps to the
/// wall's far face, 15 units in a straight line from where the recorded walk
/// began. At the server copy's arrival the tracker tests the prediction: the
/// straight line finds it beside the recorded walk; the navmesh finds it round
/// the wall (> 100), and the drawn copy is by then past the 300-unit reach —
/// the prediction is rejected.
///
/// Fails if `apply_on` ignores the navmesh: nothing is rejected.
#[test]
fn the_navmesh_changes_a_controlled_agents_correction() {
    use eden_pathing::testing::{map, plane, rect};
    let nav = Navmesh::new(map(vec![plane(
        &[
            rect(0.0, 300.0, 0.0, 100.0),
            rect(0.0, 100.0, 100.0, 1100.0),
            rect(110.0, 300.0, 100.0, 1100.0),
            rect(0.0, 300.0, 1100.0, 1200.0),
        ],
        &[],
    )]));
    let run = |navmesh: Option<&Navmesh>| {
        let mut w = World::new(Replica::View);
        let player = AgentId(1);
        for event in [
            WorldEvent::Connect { instance_ms: 1000 },
            WorldEvent::Create(Spawn {
                direction: [0.0, 1.0],
                ..Spawn::standing(player, 0x3000_0001, MapPoint::new(95.0, 600.0, 0))
            }),
        ] {
            apply_on(&mut w, navmesh, event).expect("applies");
        }
        w.set_local_player(player);
        let order = match navmesh {
            Some(nav) => w.order_move(MapPoint::new(95.0, 1050.0, 0), &nav.query()),
            None => w.order_move(MapPoint::new(95.0, 1050.0, 0), &eden_pathing::StraightLine),
        };
        order.expect("an order");
        let frames = |w: &mut World, n: u32| {
            for _ in 0..n {
                apply_on(w, navmesh, WorldEvent::Advance { delta_ms: 20 }).expect("ticks");
                advance_view_on(w, navmesh, 20).expect("a frame");
            }
        };
        // 1.2 s: the drawn copy is ~345 units north, past the 300-unit reach.
        frames(&mut w, 60);
        apply_on(
            &mut w,
            navmesh,
            WorldEvent::UpdateMovePath {
                agent: player,
                dest: MapPoint::new(110.0, 600.0, 0),
                plane: 0,
            },
        )
        .expect("the server copy steps east, behind the wall");
        frames(&mut w, 10);
        w.stats().prediction_rejected
    };
    assert_eq!(run(None), 0, "the straight line keeps the prediction");
    assert_eq!(run(Some(&nav)), 1, "round the wall it is out of reach");
}
