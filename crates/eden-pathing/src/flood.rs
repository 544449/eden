//! The flood over the static navmesh: which trapezoids can be walked to from some others.
//!
//! It crosses the links between a plane's trapezoids and the paired portals between planes. The
//! cartographer's walk (with travel gates) and the quest path's goal check (with teleporters)
//! both run it.
//!
//! **Allocation.** A set and a queue of at most the map's trapezoids each.

use std::collections::HashSet;

use eden_assets::map::Trapezoid;

use crate::{BlockedPlanes, PORTAL_FLAG_SKIP, PathMap, TrapId};

/// The trapezoids reachable from `seeds`, the seeds included.
///
/// A portal flagged [`PORTAL_FLAG_SKIP`] or into a plane in `blocked` is not taken, nor a step
/// `step` refuses. `links` are extra one-way steps (teleporters), taken without asking `step`.
#[must_use]
pub fn flood(
    map: &PathMap,
    seeds: &[TrapId],
    links: &[(TrapId, TrapId)],
    blocked: &BlockedPlanes,
    step: impl Fn(&Trapezoid, &Trapezoid) -> bool,
) -> HashSet<TrapId> {
    let mut seen: HashSet<TrapId> = HashSet::new();
    let mut queue: Vec<TrapId> = Vec::new();
    for &s in seeds {
        if seen.insert(s) {
            queue.push(s);
        }
    }
    while let Some(id) = queue.pop() {
        for &(_, to) in links.iter().filter(|&&(from, _)| from == id) {
            if seen.insert(to) {
                queue.push(to);
            }
        }
        let Some((plane, cell)) = map.trapezoid(id) else {
            continue;
        };
        let mut next: Vec<TrapId> = cell
            .above()
            .into_iter()
            .chain(cell.below())
            .flatten()
            .filter_map(|n| map.trap_id(plane, n))
            .collect();
        for portal in [cell.left_portal(), cell.right_portal()]
            .into_iter()
            .flatten()
        {
            let Some((p, Some(pair))) = map.portal(plane, portal) else {
                continue;
            };
            if p.flags & PORTAL_FLAG_SKIP != 0 || blocked.contains(u32::from(p.neighbour_plane)) {
                continue;
            }
            next.extend(map.portal_trapezoids(pair));
        }
        for n in next {
            if !seen.contains(&n)
                && let Some((_, t)) = map.trapezoid(n)
                && step(cell, t)
            {
                seen.insert(n);
                queue.push(n);
            }
        }
    }
    seen
}
