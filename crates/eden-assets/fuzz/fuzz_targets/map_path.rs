#![no_main]

use eden_assets::map::{NodeRef, PathChunk, Plane, Trapezoid};
use libfuzzer_sys::fuzz_target;

// The `Path` chunk (`baseId 8`) — the trapezoidal decomposition that is the
// map's real collision geometry, and the highest-complexity untrusted-input
// surface in the crate: three multiplicative attacker-controlled layers
// (`plane_count`, then eight per-plane counts, then the portal and obstacle
// runs), and seven distinct index kinds each resolved from a raw `u32`.
//
// Parsing alone would be a weak target here. The module's central claim is
// that every index is resolved and **range-checked at parse**, so an index
// reaching a consumer always names an element that exists — `NodeRef` and
// `SinkNode` state it outright, the latter noting the client converts the raw
// value straight to a pointer with no bounds check. That claim is what this
// target checks: after a successful parse, every stored index is re-resolved
// against the array it names, so a missed check surfaces here rather than in
// whatever walks the DAG.
fuzz_target!(|data: &[u8]| {
    let Ok(chunk) = PathChunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes <= data.len());

    for plane in &chunk.planes {
        let traps = plane.trapezoids.len();

        // `IndexKind::Root` and `IndexKind::Child`.
        check_node(plane, plane.root);
        for node in &plane.x_nodes {
            for child in [node.left, node.right].into_iter().flatten() {
                check_node(plane, child);
            }
        }
        for node in &plane.y_nodes {
            for child in [node.above, node.below].into_iter().flatten() {
                check_node(plane, child);
            }
        }

        // `IndexKind::SinkTrapezoid`.
        for sink in &plane.sink_nodes {
            assert!(
                (sink.trapezoid as usize) < traps,
                "sink trapezoid {} of {traps}",
                sink.trapezoid
            );
        }

        // `IndexKind::Neighbour` and `IndexKind::Portal`.
        for trapezoid in &plane.trapezoids {
            for index in trapezoid
                .above()
                .into_iter()
                .chain(trapezoid.below())
                .flatten()
            {
                assert!((index as usize) < traps, "neighbour {index} of {traps}");
            }
            for index in [trapezoid.left_portal(), trapezoid.right_portal()]
                .into_iter()
                .flatten()
            {
                assert!(
                    usize::from(index) < plane.portals.len(),
                    "portal {index} of {}",
                    plane.portals.len()
                );
            }
        }

        // `IndexKind::PortalRun` and `IndexKind::PortalTrapezoid`.
        // `portal_trapezoids` returns `None`
        // only for a portal of a different plane, so a portal of *this* plane
        // must resolve.
        for portal in &plane.portals {
            let run = plane
                .portal_trapezoids(portal)
                .expect("a portal of this plane must resolve its run");
            assert_eq!(run.len(), usize::from(portal.trapezoid_count));
            for &index in run {
                assert!((index as usize) < traps, "portal run entry {index}");
            }
            // The neighbour plane is unbounded, as in the client
            // (`map::path` `read_portal`): a key, not an index.
        }

        // Sentinels must never be produced as resolved indices.
        for trapezoid in &plane.trapezoids {
            for slot in trapezoid
                .above()
                .into_iter()
                .chain(trapezoid.below())
                .flatten()
            {
                assert_ne!(slot, Trapezoid::NO_NEIGHBOUR);
            }
        }
    }

    // Tag 13: each grid cell names a run of the obstacle array, and the count
    // "never exceeds the obstacle count ... and is checked here"
    // (`IndexKind::ObstacleRun`).
    let grid = &chunk.obstacles;
    assert_eq!(
        grid.cells.len(),
        usize::from(grid.width).saturating_mul(usize::from(grid.height))
    );
    for cell in &grid.cells {
        let start = usize::from(cell.first);
        let end = start
            .checked_add(usize::from(cell.count))
            .expect("obstacle run must not overflow");
        assert!(
            grid.obstacles.get(start..end).is_some(),
            "obstacle run {start}..{end} of {}",
            grid.obstacles.len()
        );
    }
});

fn check_node(plane: &Plane, node: NodeRef) {
    let (index, len, what) = match node {
        NodeRef::X(i) => (i, plane.x_nodes.len(), "x"),
        NodeRef::Y(i) => (i, plane.y_nodes.len(), "y"),
        NodeRef::Sink(i) => (i, plane.sink_nodes.len(), "sink"),
    };
    assert!((index as usize) < len, "{what} node {index} of {len}");
}
