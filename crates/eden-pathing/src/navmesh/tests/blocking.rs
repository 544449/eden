//! `StoC 273 PropState` into the session navmesh's blocked planes:
//! a gate plane bound to a prop's layer, closed and opened
//! by the records, asked through the query the world asks.

use eden_assets::map::path::PlaneBinding;

use super::super::{Navmesh, PropStates};
use crate::testing::two_planes;
use crate::{MapPoint, PathMap, PathOutcome, SearchLimits, find_path};

/// The gate's tag; it names prop 7, whose layer 1 is plane 1.
const GATE: u16 = 0x30;
/// A tag naming prop 8, which carries no plane.
const NO_PLANE: u16 = 0x31;
/// A tag the map does not have.
const UNKNOWN: u16 = 0x99;
/// The gate's layer, as a `changedMask` / `state` bit.
const GATE_BIT: u32 = 1 << 1;
/// The prop's other layer (no plane bound).
const OTHER_BIT: u32 = 1 << 0;

/// The builder's two planes (plane 0 x 0..100, a right portal into plane 1
/// x 100..200), plane 1 bound to prop 7's layer 1.
fn gate() -> Navmesh {
    let mut chunk = two_planes(0).chunk().clone();
    chunk.planes.get_mut(1).expect("two planes").binding = Some(PlaneBinding { prop: 7, layer: 1 });
    Navmesh::new(PathMap::new(chunk).expect("the portals pair"))
        .with_prop_tags([(GATE, 7), (NO_PLANE, 8)])
}

/// What the search answers from plane 0 to plane 1 through the navmesh's
/// query: `true` when it finds the way through the portal.
fn crosses(nav: &Navmesh) -> bool {
    let q = nav.query();
    let out = find_path(
        q.map,
        q.blocked,
        MapPoint::new(50.0, 50.0, 0),
        MapPoint::new(150.0, 50.0, 1),
        SearchLimits::MOVEMENT,
    );
    match out {
        PathOutcome::Found(w) => {
            assert!(w.iter().any(|p| p.point.plane == 1), "{w:?}");
            true
        }
        // The closed gate: the straight walk stops at the portal, on plane 0.
        PathOutcome::Walked(w) => {
            assert!(w.iter().all(|p| p.point.plane == 0), "{w:?}");
            false
        }
        other => panic!("{other:?}"),
    }
}

/// `nav` synced to `props`, then asked.
fn crosses_after(nav: &mut Navmesh, props: &PropStates) -> bool {
    nav.sync_props(props);
    crosses(nav)
}

/// A closed layer's plane is refused and the walk stops at the wall — the
/// record kept before this navmesh existed (the viewer loads its navmesh
/// after the worker kept the `273`s) — and the record that opens it lets the
/// path through.
///
/// Fails when a navmesh's first `sync_props` reads nothing (it starts synced):
/// the closed gate is crossed.
#[test]
fn a_closed_gate_is_refused_and_an_opened_one_crossed() {
    let mut props = PropStates::default();
    props.apply(GATE, GATE_BIT, GATE_BIT);
    let mut nav = gate();
    assert!(!crosses_after(&mut nav, &props), "closed");
    props.apply(GATE, 0, GATE_BIT);
    assert!(crosses_after(&mut nav, &props), "opened");
}

/// Only `changedMask`'s bits move: a record that changes the other layer
/// leaves the gate's bit alone whatever `state` says there, and one record
/// changing both layers sets each from `state`. A record with no changed
/// bit (the load's `273 {tag, 0, 0}`) changes nothing.
///
/// Fails when `apply` stores `state` whole: the second record opens the gate.
#[test]
fn only_the_changed_bits_move() {
    let mut nav = gate();
    let mut props = PropStates::default();
    assert!(crosses_after(&mut nav, &props), "open at load");
    props.apply(GATE, GATE_BIT, GATE_BIT);
    props.apply(GATE, 0, OTHER_BIT);
    assert!(
        !crosses_after(&mut nav, &props),
        "the other layer changed; the gate stays shut"
    );
    props.apply(GATE, OTHER_BIT, OTHER_BIT | GATE_BIT);
    assert_eq!(props.states().get(&GATE), Some(&OTHER_BIT));
    assert!(crosses_after(&mut nav, &props), "two bits: the gate opened");
    let before = props.version();
    props.apply(GATE, GATE_BIT, 0);
    assert_eq!(props.version(), before, "no changed bit: no change");
    assert!(crosses_after(&mut nav, &props));
}

/// A tag the map does not have and a layer no plane is bound to block
/// nothing; a map load reopens every gate.
///
/// Fails when `reset` keeps the states (or does not move the version): the gate
/// stays shut after the load.
#[test]
fn unknown_tags_block_nothing_and_a_map_load_reopens() {
    let mut nav = gate();
    let mut props = PropStates::default();
    props.apply(UNKNOWN, GATE_BIT, GATE_BIT);
    props.apply(NO_PLANE, GATE_BIT | OTHER_BIT, GATE_BIT | OTHER_BIT);
    props.apply(GATE, OTHER_BIT, OTHER_BIT);
    assert!(crosses_after(&mut nav, &props));
    props.apply(GATE, GATE_BIT, GATE_BIT);
    assert!(!crosses_after(&mut nav, &props));
    props.reset();
    assert!(crosses_after(&mut nav, &props), "the map load reopened it");
}
