//! The portal graph of one route query (`BuildPortalGraph`,
//! `PathfindingWindow.cpp` :1363).
//!
//! - **Nodes** are connection endpoints, deduplicated per **map id** within
//!   [`DEDUPE`] units (`lround(pos / 32)`), never merged across map ids
//!   (GWToolbox's file-hash `resolve` does).
//! - **Crossing edges**: one per connection, [`CROSSING_COST`] × the lower
//!   endpoint multiplier; the reverse too unless one-way. A `Disabled`
//!   endpoint, a `None` (0) map, a blacklisted map pair or (when start and
//!   goal share a continent) an endpoint on another continent drops it.
//! - **Start and goal** nodes join the same table.
//! - **Intra edges**: every pair of nodes on one **mesh** (the map's file id
//!   when known, else the map itself), both directions, the straight
//!   distance as an optimistic estimate that `LazySP` refines with a walk on
//!   the edge's own map. A positionless start or goal joins its mesh with
//!   free edges instead.
//!
//! Eden's order where GWToolbox's is a hash map's: meshes in ascending key
//! order (`by_mesh` is an `unordered_map` upstream), so equal-cost ties break
//! the same way on every run.

use std::collections::{BTreeMap, BTreeSet};

use crate::MapPoint;

use super::super::service::MapId;
use super::Meshes;
use super::connections::{ConnectionType, Connections};

/// `CROSSING_COST`: a crossing's cost in game units, so a route takes fewer
/// loading screens unless the walk saved is longer.
pub const CROSSING_COST: f32 = 2_500.0;

/// `Q`: endpoints of one map within this many units are one node.
pub const DEDUPE: f32 = 32.0;

/// `MeshKeyFor`'s mark on a map without a known file id.
const NO_FILE_MESH: u64 = 1 << 40;

/// What an edge is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A portal crossing (a connection).
    Crossing,
    /// A walk on one mesh, refinable.
    Intra,
    /// A positionless endpoint's free join (not refinable).
    Free,
}

/// One node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Node {
    pub(super) map: MapId,
    pub(super) pos: [f32; 2],
    /// The plane its walks start or end on: 0 for a portal, whose plane is not known.
    pub(super) plane: u32,
    pub(super) mesh: u64,
}

impl Node {
    pub(super) const fn point(&self) -> MapPoint {
        MapPoint::new(self.pos[0], self.pos[1], self.plane)
    }
}

/// One directed edge (`PGEdge`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Edge {
    pub(super) to: usize,
    pub(super) kind: Kind,
    /// The optimistic weight (straight distance for intra, the crossing cost).
    pub(super) est: f32,
    pub(super) evaluated: bool,
    /// The walk's length once evaluated.
    pub(super) real: f32,
    /// The map an intra edge walks on.
    pub(super) owner: MapId,
}

impl Edge {
    /// The weight Dijkstra uses now.
    pub(super) fn weight(&self) -> f32 {
        if self.kind == Kind::Intra && self.evaluated {
            self.real
        } else {
            self.est
        }
    }
}

/// The graph of one query.
#[derive(Clone, Debug, Default)]
pub(super) struct PortalGraph {
    pub(super) nodes: Vec<Node>,
    pub(super) adj: Vec<Vec<Edge>>,
    pub(super) start: usize,
    pub(super) goal: usize,
    /// Each intra edge's walk (by `(node, edge index)`) as `LazySP` refined
    /// it, so the legs reuse it instead of walking the same edge again.
    pub(super) walks: BTreeMap<(usize, usize), super::Walk>,
}

/// One route query's ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ends {
    pub(super) src: MapId,
    pub(super) start: Option<MapPoint>,
    pub(super) dst: MapId,
    pub(super) goal: Option<MapPoint>,
}

/// `std::lround(v / Q)` as a hashable key (`+ 0.0` folds `-0` into `0`).
fn cell(v: f32) -> u32 {
    ((v / DEDUPE).round() + 0.0).to_bits()
}

/// `GW::GetDistance`.
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// `MeshKeyFor`.
pub(super) fn mesh_key(meshes: &dyn Meshes, map: MapId) -> u64 {
    meshes
        .file_id(map)
        .map_or(NO_FILE_MESH | u64::from(map.0), u64::from)
}

impl PortalGraph {
    fn add_node(
        &mut self,
        index: &mut BTreeMap<(u32, u32, u32), usize>,
        meshes: &dyn Meshes,
        map: MapId,
        pos: [f32; 2],
    ) -> usize {
        let key = (map.0, cell(pos[0]), cell(pos[1]));
        if let Some(&i) = index.get(&key) {
            return i;
        }
        let i = self.nodes.len();
        self.nodes.push(Node {
            map,
            pos,
            plane: 0,
            mesh: mesh_key(meshes, map),
        });
        self.adj.push(Vec::new());
        index.insert(key, i);
        i
    }

    fn add_edge(&mut self, a: usize, b: usize, kind: Kind, est: f32, owner: MapId) {
        if let Some(list) = self.adj.get_mut(a) {
            list.push(Edge {
                to: b,
                kind,
                est,
                evaluated: false,
                real: 0.0,
                owner,
            });
        }
    }

    /// `BuildPortalGraph`.
    pub(super) fn build(
        conns: &Connections,
        meshes: &dyn Meshes,
        ends: Ends,
        blacklist: &BTreeSet<(MapId, MapId)>,
    ) -> Self {
        let mut g = Self::default();
        let mut index = BTreeMap::new();
        let (src_c, dst_c) = (meshes.continent(ends.src), meshes.continent(ends.dst));
        let route_continent = match (src_c, dst_c) {
            (Some(a), Some(b)) if a == b => Some(a),
            _ => None,
        };
        let off_continent = |m: MapId| {
            route_continent.is_some_and(|rc| meshes.continent(m).is_some_and(|c| c != rc))
        };
        for c in conns.rows() {
            if c.from.kind == ConnectionType::Disabled || c.to.kind == ConnectionType::Disabled {
                continue;
            }
            if c.from.map.0 == 0 || c.to.map.0 == 0 {
                continue;
            }
            if off_continent(c.from.map) || off_continent(c.to.map) {
                continue;
            }
            let a = g.add_node(&mut index, meshes, c.from.map, c.from.pos);
            let b = g.add_node(&mut index, meshes, c.to.map, c.to.pos);
            let mult = c
                .from
                .kind
                .cost_multiplier()
                .min(c.to.kind.cost_multiplier());
            let cross = CROSSING_COST * mult;
            if !blacklist.contains(&(c.from.map, c.to.map)) {
                g.add_edge(a, b, Kind::Crossing, cross, MapId(0));
            }
            if !c.one_way && !blacklist.contains(&(c.to.map, c.from.map)) {
                g.add_edge(b, a, Kind::Crossing, cross, MapId(0));
            }
        }
        g.start = g.add_node(
            &mut index,
            meshes,
            ends.src,
            ends.start.map_or([0.0, 0.0], |p| [p.x, p.y]),
        );
        g.goal = g.add_node(
            &mut index,
            meshes,
            ends.dst,
            ends.goal.map_or([0.0, 0.0], |p| [p.x, p.y]),
        );
        // A portal at the same spot is one node with the end: it takes the end's plane.
        for (i, end) in [(g.goal, ends.goal), (g.start, ends.start)] {
            if let (Some(node), Some(p)) = (g.nodes.get_mut(i), end.filter(|p| p.plane != 0)) {
                node.plane = p.plane;
            }
        }
        let mut by_mesh: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (i, n) in g.nodes.iter().enumerate() {
            by_mesh.entry(n.mesh).or_default().push(i);
        }
        let positionless = |i: usize, g: &Self| {
            (i == g.start && ends.start.is_none()) || (i == g.goal && ends.goal.is_none())
        };
        for idxs in by_mesh.values() {
            for (k, &ai) in idxs.iter().enumerate() {
                for &bi in idxs.iter().skip(k.saturating_add(1)) {
                    let (Some(&na), Some(&nb)) = (g.nodes.get(ai), g.nodes.get(bi)) else {
                        continue;
                    };
                    if positionless(ai, &g) || positionless(bi, &g) {
                        g.add_edge(ai, bi, Kind::Free, 0.0, MapId(0));
                        g.add_edge(bi, ai, Kind::Free, 0.0, MapId(0));
                        continue;
                    }
                    let est = distance(na.pos, nb.pos);
                    g.add_edge(ai, bi, Kind::Intra, est, na.map);
                    g.add_edge(bi, ai, Kind::Intra, est, nb.map);
                }
            }
        }
        g
    }
}
