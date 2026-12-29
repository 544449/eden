//! The Cartographer's continent bake:
//! which 32 × 32 world-map squares of each continent have standable ground,
//! and which squares that ground can credit, computed from the user's
//! archive at runtime. GWToolbox ships the same data as a baked table
//! (`CartographyData.h`); Eden does not ship that table
//! and builds its own.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | Every map that `AreaInfo` places on the world map (`flags & 0x20 == 0`, map id ≥ 1), by its map file (`maps_constant_data.h` via [`eden_pathing::milepath::service::default_map_files`]); | GWToolbox `CartographerBake.cpp` `StartBake` / `BakeMap` | port |
//! | The map's world-map rect: rect A, else rect B | GWToolbox `GetMapWorldMapBounds` (`ToolboxUtils.cpp`) | port |
//! | A map whose rect is empty is skipped (**OURS**: the client's transform collapses it onto the rect's origin; GWToolbox's anchor spreads its ground along square column 0, squares no rect credits) | — | Eden choice |
//! | Game ↔ world map through that rect and the map's own game rect (`MapParameters`) | the client's game-to-world-map transform ([`crate::maps::transform::game_to_world_map`]) | **differs from GWToolbox**, whose anchor adds 1 to `y` (`WorldMapWidget.cpp` `GetMapWorldAnchor`) |
//! | A square `(cx, cy)` spans world map `[32cx, 32cx + 32) × [32cy, 32cy + 32)`, the fog grid's own cells (`>> 5`) | [`super::Cartography::update`] | GWToolbox's rows are `(32r, 32r + 32]` in its shifted frame |
//! | Playable ground: the trapezoids flooded from each travel gate's trapezoids (centres within the gate's radius), the other gates blocking, unioned with the largest component (all gates blocking); the walk crosses `adjacent` and paired portals, not a portal with flag `0x04`; a gate blocks a step whose segment between trapezoid centres passes within its radius | GWToolbox `CartographerWidget.cpp` `PlayableTrapezoids` / `FloodIndexed` / `LargestComponent`, `Pathing.cpp` `CrossesTravelDoorway` | port |
//! | A travel gate: a prop whose model is one of eight file ids, radius `+0x2a` (400 when not positive) | GWToolbox `PathingMapDataLoader` `ParsePortalProps`, `IsPortalModelFileId`, `Pathing.cpp` `PortalHalfWidth` | port |
//! | `_glitched`: flooded from the playable set with no gate blocking; `_any`: every trapezoid | `PlayableTrapezoids`, `BakeMap` | port |
//! | A trapezoid's squares: its bounding box's contact squares, each kept when the trapezoid overlaps the square's game box (clip; area, else an edge point below the box's max) | `CartographerInternal.h` `ForEachTileOfTrapezoid`, `Pathing.cpp` `TrapezoidOverlapsBox` | port |
//! | `creditable` = the map's squares dilated by Chebyshev 1, clipped to `[⌊x0/32⌋ − 1, ⌈x1/32⌉ + 1)` (same in `y`) of **that** map's rect | `BakeMap`'s `dilate`, `InCreditableBoundsOf` (kMaskRadius 1, kBoundarySlack 1) | port; GWToolbox's `y` floor is `⌈(y − 1/64)/32⌉ − 1`, one row lower on a multiple of 32 |
//!
//! **Bounds** (the cache file is untrusted input): a mask is refused past
//! [`MAX_MASK_SIDE`] squares a side or with a bit count its bytes cannot
//! hold; at most [`MAX_CONTINENTS`] continents. The bake reads one map file
//! at a time (the caller's `fetch`), holding that map's parsed navmesh.
//!
//! Source: the walk, the gate model ids and the tile rules transcribed
//! from GWToolbox (`CartographerBake.cpp`, `CartographerInternal.h`,
//! `CartographerWidget.cpp`, `Pathing.cpp`, `PathingMapDataLoader.cpp`,
//! branch `upstream/dev`); the transform is the client's.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "square indices from finite world-map floats; masks bounded by MAX_MASK_SIDE"
)]

use std::collections::{BTreeMap, BTreeSet, HashSet};

use eden_assets::map::{ChunkTag, MapChunks, PropsChunk, Trapezoid};
use eden_pathing::{BlockedPlanes, PathMap, TrapId};

use crate::maps::transform::{GamePos, game_to_world_map, world_map_to_game};
use crate::maps::world_map::{Rect4f, Rect4u, WorldMapPos, ZoneMapData};

/// A square's side, world-map units.
pub const SQUARE: f32 = 32.0;
/// The dilation radius of `creditable` (`kMaskRadius`).
pub const MASK_RADIUS: i32 = 1;
/// Credit reaches this many squares past a map's rect (`kBoundarySlack`).
pub const BOUNDARY_SLACK: i32 = 1;
/// A gate's half width when its prop gives none (`kUnknownPortalHalfWidth`).
pub const UNKNOWN_GATE_HALF_WIDTH: f32 = 400.0;
/// The travel gates' model files (`IsPortalModelFileId`).
pub const GATE_MODELS: [u32; 8] = [
    0x4e6b2, 0x3c5ac, 0xa825, 0xe723, 0x858b, 0x28da0, 0x1c533, 0x5e77a,
];
/// A portal the walk does not cross (`portal.flags & 0x04`).
const NO_PATHING: u8 = 0x04;
/// The map flag: not on the world map.
const FLAG_HIDDEN: u32 = 0x20;
/// The largest mask side the cache accepts.
pub const MAX_MASK_SIDE: i32 = 4096;
/// The most continents the cache accepts.
pub const MAX_CONTINENTS: usize = 16;

/// A square, `(cx, cy)`.
pub type Square = (i32, i32);

/// A travel gate: blocks a step that passes within `radius_sq`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    /// Game position.
    pub pos: [f32; 2],
    /// Radius², game units.
    pub radius_sq: f32,
}

/// One map file's ground: its navmesh, gates and game rect.
#[derive(Clone, Debug)]
pub struct MapGround {
    /// The navmesh.
    pub path: PathMap,
    /// The travel gates.
    pub gates: Vec<Gate>,
    /// `MapParameters`' rect: `x0, y0, x1, y1`.
    pub rect: Rect4f,
}

/// A map file's ground, `None` without a navmesh or a rect.
#[must_use]
pub fn map_ground(bytes: &[u8]) -> Option<MapGround> {
    let container = MapChunks::parse(bytes).ok()?;
    let r = eden_pathing::navmesh::map_parameters(&container)?.rect;
    let path = eden_pathing::navmesh::path_map_from_container(bytes).ok()?;
    Some(MapGround {
        path,
        gates: gates(&container),
        rect: Rect4f {
            x0: r.min_x,
            y0: r.min_y,
            x1: r.max_x,
            y1: r.max_y,
        },
    })
}

/// `ParsePortalProps`: the props whose model is a travel gate.
fn gates(container: &MapChunks<'_>) -> Vec<Gate> {
    let props = container
        .by_tag(ChunkTag::Props)
        .filter(|c| !c.id.is_path_table())
        .last()
        .and_then(|c| PropsChunk::parse(c.bytes).ok());
    let table = container
        .by_tag(ChunkTag::Props)
        .filter(|c| c.id.is_path_table())
        .last()
        .and_then(|c| crate::map_content::geometry::props_path_table(c.bytes));
    let (Some(props), Some(table)) = (props, table) else {
        return Vec::new();
    };
    props
        .props
        .iter()
        .filter(|p| {
            table
                .get(usize::from(p.filename_index))
                .copied()
                .flatten()
                .is_some_and(|id| GATE_MODELS.contains(&id))
        })
        .map(|p| {
            let r = if p.unknown_2a > 0.0 {
                p.unknown_2a
            } else {
                UNKNOWN_GATE_HALF_WIDTH
            };
            Gate {
                pos: [p.position[0], p.position[1]],
                radius_sq: r * r,
            }
        })
        .collect()
}

/// `TrapezoidCentre`.
fn centre(t: &Trapezoid) -> [f32; 2] {
    [
        (t.x_top_left + t.x_top_right + t.x_bottom_left + t.x_bottom_right) * 0.25,
        f32::midpoint(t.y_top, t.y_bottom),
    ]
}

/// `DistanceToSegmentSq(p, a, b)`.
fn segment_distance_sq(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ox, oy) = (a[0] + dx * t - p[0], a[1] + dy * t - p[1]);
    ox * ox + oy * oy
}

/// `CrossesTravelDoorway`.
fn crosses(gates: &[Gate], a: [f32; 2], b: [f32; 2]) -> bool {
    gates
        .iter()
        .any(|g| segment_distance_sq(g.pos, a, b) < g.radius_sq)
}

/// The planes' trapezoids as `(plane, local index, id)`.
fn all_traps(path: &PathMap) -> impl Iterator<Item = (u32, u32, TrapId)> + '_ {
    (0..)
        .map_while(move |p| path.plane(p).map(|plane| (p, plane)))
        .flat_map(move |(p, plane)| {
            (0..plane.trapezoids.len()).filter_map(move |i| {
                let i = u32::try_from(i).ok()?;
                Some((p, i, path.trap_id(p, i)?))
            })
        })
}

/// `FloodIndexed`: the trapezoids reachable from `seeds` across adjacency
/// and paired portals, a step blocked when it crosses a gate; a portal into
/// a plane in `blocked` is not taken (GWToolbox `FindReachableTrapezoids`,
/// `Pathing.cpp :698`: `blockedPlanes[target] & 1`).
fn flood(
    path: &PathMap,
    seeds: &[TrapId],
    gates: &[Gate],
    honour_no_pathing: bool,
    blocked: &BlockedPlanes,
) -> HashSet<TrapId> {
    let mut comp: HashSet<TrapId> = HashSet::new();
    let mut queue: Vec<TrapId> = Vec::new();
    for &s in seeds {
        if comp.insert(s) {
            queue.push(s);
        }
    }
    let mut head = 0;
    while let Some(&id) = queue.get(head) {
        head += 1;
        let Some((plane, trap)) = path.trapezoid(id) else {
            continue;
        };
        let from = centre(trap);
        let mut next: Vec<TrapId> = trap
            .above()
            .into_iter()
            .chain(trap.below())
            .flatten()
            .filter_map(|n| path.trap_id(plane, n))
            .collect();
        for portal in [trap.left_portal(), trap.right_portal()]
            .into_iter()
            .flatten()
        {
            let Some((p, Some(pair))) = path.portal(plane, portal) else {
                continue;
            };
            if honour_no_pathing && p.flags & NO_PATHING != 0 {
                continue;
            }
            if blocked.contains(u32::from(p.neighbour_plane)) {
                continue;
            }
            next.extend(path.portal_trapezoids(pair));
        }
        for n in next {
            if comp.contains(&n) {
                continue;
            }
            let Some((_, t)) = path.trapezoid(n) else {
                continue;
            };
            if crosses(gates, from, centre(t)) {
                continue;
            }
            comp.insert(n);
            queue.push(n);
        }
    }
    comp
}

/// The gates that still block a walk starting at `at`: those `at` stands
/// in are dropped - a walk from inside a gate's radius would have every
/// first step blocked (GWToolbox `FindReachableTrapezoids`, `Pathing.cpp:
/// 672-680`: "you arrive on top of one every time you zone in through it").
/// Measured on map 214476: from on top of a gate the walk kept 1 trapezoid
/// of 1,270 in 5 of 6 cases, 639-695 with the gate dropped.
#[must_use]
pub fn gates_outside(gates: &[Gate], at: [f32; 2]) -> Vec<Gate> {
    gates
        .iter()
        .copied()
        .filter(|g| {
            let (dx, dy) = (at[0] - g.pos[0], at[1] - g.pos[1]);
            dx * dx + dy * dy >= g.radius_sq
        })
        .collect()
}

/// The trapezoids reachable from `seeds` with `gates`
/// blocking (the live walk the overlay's stand squares read).
#[must_use]
pub fn reachable(path: &PathMap, seeds: &[TrapId], gates: &[Gate]) -> HashSet<TrapId> {
    flood(path, seeds, gates, true, &BlockedPlanes::default())
}

/// [`reachable`] with the live closed planes: a portal into a plane in
/// `blocked` is not taken (the Vanquish overlay's walk).
#[must_use]
pub fn reachable_open(
    path: &PathMap,
    seeds: &[TrapId],
    gates: &[Gate],
    blocked: &BlockedPlanes,
) -> HashSet<TrapId> {
    flood(path, seeds, gates, true, blocked)
}

/// The asset chain a caller without `eden_store` holds
/// (`crate::map_content::geometry::MapLoader::asset_source`).
pub type Source = std::sync::Arc<dyn eden_store::AssetSource>;

/// Map file `file_id`'s ground out of `source`.
#[must_use]
pub fn ground_of(source: &dyn eden_store::AssetSource, file_id: u32) -> Option<MapGround> {
    crate::geometry::fetch(source, file_id)
        .ok()
        .as_deref()
        .and_then(map_ground)
}

/// [`bake`] reading the map files out of `source`.
#[must_use]
pub fn bake_source(
    zones: &[ZoneMapData],
    files: &BTreeMap<u32, u32>,
    source: &dyn eden_store::AssetSource,
) -> Bake {
    bake(zones, files, &mut |id| {
        crate::geometry::fetch(source, id).ok().map(|b| b.to_vec())
    })
}

/// `LargestComponent`: every gate blocking.
fn largest_component(path: &PathMap, gates: &[Gate]) -> HashSet<TrapId> {
    let mut seen: HashSet<TrapId> = HashSet::new();
    let mut best: HashSet<TrapId> = HashSet::new();
    for (_, _, id) in all_traps(path) {
        if seen.contains(&id) {
            continue;
        }
        let comp = flood(path, &[id], gates, true, &BlockedPlanes::default());
        seen.extend(comp.iter().copied());
        if comp.len() > best.len() {
            best = comp;
        }
    }
    best
}

/// `PlayableTrapezoids`: the ground a player can stand on (`gated`), and
/// the same ground walked as if no gate stopped them (`open`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playable {
    /// Gates blocking.
    pub gated: HashSet<TrapId>,
    /// Gates open (the `_glitched` walk).
    pub open: HashSet<TrapId>,
}

/// [`Playable`] for a map's navmesh and gates.
#[must_use]
pub fn playable(path: &PathMap, gates: &[Gate]) -> Playable {
    let mut standing: HashSet<TrapId> = HashSet::new();
    for (i, door) in gates.iter().enumerate() {
        let seeds: Vec<TrapId> = all_traps(path)
            .filter(|&(_, _, id)| {
                path.trapezoid(id).is_some_and(|(_, t)| {
                    let c = centre(t);
                    let (dx, dy) = (c[0] - door.pos[0], c[1] - door.pos[1]);
                    dx * dx + dy * dy < door.radius_sq
                })
            })
            .map(|(_, _, id)| id)
            .collect();
        if seeds.is_empty() {
            continue;
        }
        let others: Vec<Gate> = gates
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(_, g)| *g)
            .collect();
        standing.extend(flood(
            path,
            &seeds,
            &others,
            true,
            &BlockedPlanes::default(),
        ));
    }
    standing.extend(largest_component(path, gates));
    let mut seeds: Vec<TrapId> = standing.iter().copied().collect();
    seeds.sort_unstable();
    let open = flood(path, &seeds, &[], true, &BlockedPlanes::default());
    Playable {
        gated: standing,
        open,
    }
}

/// Where a map sits on the world map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The map's world-map rect (`GetMapWorldMapBounds`).
    pub zone: Rect4u,
    /// The map's game rect.
    pub game: Rect4f,
}

impl Placement {
    /// Game → world map.
    #[must_use]
    pub fn to_world_map(&self, p: [f32; 2]) -> [f32; 2] {
        let w = game_to_world_map(self.zone, self.game, GamePos { x: p[0], y: p[1] });
        [w.x, w.y]
    }

    /// World map → game.
    #[must_use]
    pub fn to_game(&self, wm: [f32; 2]) -> [f32; 2] {
        let g = world_map_to_game(self.zone, self.game, WorldMapPos { x: wm[0], y: wm[1] });
        [g.x, g.y]
    }

    /// `InCreditableBoundsOf(map, cx, cy)`: the rect's squares plus
    /// [`BOUNDARY_SLACK`].
    #[must_use]
    pub fn creditable(&self, (cx, cy): Square) -> bool {
        let z = self.zone;
        let lo = |v: u32| (v as f32 / SQUARE).floor() as i32 - BOUNDARY_SLACK;
        let hi = |v: u32| (v as f32 / SQUARE).ceil() as i32 + BOUNDARY_SLACK;
        cx >= lo(z.x0) && cx < hi(z.x1) && cy >= lo(z.y0) && cy < hi(z.y1)
    }
}

/// `GetMapWorldMapBounds` as an outpost observes it (its default, and what
/// every caller here asks): rect A unless all four of its sides are 0, then
/// rect B. A rect with `x0` 0 alone is a real rect on the map's left edge.
#[must_use]
pub const fn world_map_bounds(zone: &ZoneMapData) -> Rect4u {
    let a = zone.rect_a;
    if a.x0 == 0 && a.y0 == 0 && a.x1 == 0 && a.y1 == 0 {
        zone.rect_b
    } else {
        a
    }
}

/// One clip of `ClipHalfPlane`: keep the side `>= limit` (`above`) or
/// `<= limit` of `x` (or `y` when `on_y`).
fn clip(poly: &[[f32; 2]], on_y: bool, limit: f32, above: bool) -> Vec<[f32; 2]> {
    let coord = |p: [f32; 2]| if on_y { p[1] } else { p[0] };
    let inside = |p: [f32; 2]| {
        if above {
            coord(p) >= limit
        } else {
            coord(p) <= limit
        }
    };
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, &a) in poly.iter().enumerate() {
        let Some(&b) = poly.get((i + 1) % poly.len()) else {
            continue;
        };
        let a_in = inside(a);
        if a_in {
            out.push(a);
        }
        if a_in == inside(b) {
            continue;
        }
        let da = coord(a) - limit;
        let t = da / (da - (coord(b) - limit));
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// `TrapezoidOverlapsBox(t, min, max, include_edges = true)`.
#[must_use]
pub fn overlaps_box(t: &Trapezoid, min: [f32; 2], max: [f32; 2]) -> bool {
    if t.x_top_left.min(t.x_bottom_left) > max[0] || t.x_top_right.max(t.x_bottom_right) < min[0] {
        return false;
    }
    if t.y_bottom > max[1] || t.y_top < min[1] {
        return false;
    }
    let mut poly = vec![
        [t.x_top_left, t.y_top],
        [t.x_top_right, t.y_top],
        [t.x_bottom_right, t.y_bottom],
        [t.x_bottom_left, t.y_bottom],
    ];
    for (on_y, limit, above) in [
        (false, min[0], true),
        (false, max[0], false),
        (true, min[1], true),
        (true, max[1], false),
    ] {
        if poly.is_empty() {
            break;
        }
        poly = clip(&poly, on_y, limit, above);
    }
    let edge_footing = || {
        poly.iter().enumerate().any(|(i, &a)| {
            let b = poly.get((i + 1) % poly.len()).copied().unwrap_or(a);
            let mid = [f32::midpoint(a[0], b[0]), f32::midpoint(a[1], b[1])];
            (a[0] < max[0] && a[1] < max[1]) || (mid[0] < max[0] && mid[1] < max[1])
        })
    };
    if poly.len() < 3 {
        return edge_footing();
    }
    let area2: f32 = poly
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let b = poly.get((i + 1) % poly.len()).copied().unwrap_or(a);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    area2.abs() >= 1e-3 || edge_footing()
}

/// How many squares past its map's world-map rect a trapezoid is walked;
/// retail ground reaches at most 2 past it. Bounds the walk for a corrupt
/// trapezoid with huge corners.
pub const GROUND_MARGIN: i32 = 16;

/// `ForEachTileOfTrapezoid`: the squares `t` overlaps, through `at`; none
/// for a trapezoid with a non-finite corner.
pub fn trapezoid_squares(t: &Trapezoid, at: &Placement, mut f: impl FnMut(Square)) {
    let corners = [
        t.x_top_left,
        t.x_top_right,
        t.x_bottom_left,
        t.x_bottom_right,
        t.y_top,
        t.y_bottom,
    ];
    if !corners.iter().all(|v| v.is_finite()) {
        return;
    }
    let a = at.to_world_map([t.x_top_left.min(t.x_bottom_left), t.y_bottom]);
    let b = at.to_world_map([t.x_top_right.max(t.x_bottom_right), t.y_top]);
    let z = at.zone;
    let lo = |v: u32| (v as f32 / SQUARE).floor() as i32 - GROUND_MARGIN;
    let hi = |v: u32| (v as f32 / SQUARE).ceil() as i32 + GROUND_MARGIN;
    let contact_min = |v: f32| ((v / SQUARE).ceil() as i32).saturating_sub(1);
    let contact_max = |v: f32| (v / SQUARE).floor() as i32;
    let (x0, x1) = (
        contact_min(a[0].min(b[0])).max(lo(z.x0)),
        contact_max(a[0].max(b[0])).min(hi(z.x1)),
    );
    let (y0, y1) = (
        contact_min(a[1].min(b[1])).max(lo(z.y0)),
        contact_max(a[1].max(b[1])).min(hi(z.y1)),
    );
    for cy in y0..=y1 {
        for cx in x0..=x1 {
            let ca = at.to_game([cx as f32 * SQUARE, cy as f32 * SQUARE]);
            let cb = at.to_game([(cx + 1) as f32 * SQUARE, (cy + 1) as f32 * SQUARE]);
            let min = [ca[0].min(cb[0]), ca[1].min(cb[1])];
            let max = [ca[0].max(cb[0]), ca[1].max(cb[1])];
            if overlaps_box(t, min, max) {
                f((cx, cy));
            }
        }
    }
}

/// One continent's six square sets (`ContinentBake`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContinentSquares {
    /// Ground a player can stand on.
    pub standable: BTreeSet<Square>,
    /// What that ground credits.
    pub creditable: BTreeSet<Square>,
    /// Standable with gates open.
    pub standable_glitched: BTreeSet<Square>,
    /// Creditable with gates open.
    pub creditable_glitched: BTreeSet<Square>,
    /// Every trapezoid's squares.
    pub standable_any: BTreeSet<Square>,
    /// What any ground credits.
    pub creditable_any: BTreeSet<Square>,
    /// Maps baked into it.
    pub maps: u32,
}

/// `BakeMap`: one map's squares into its continent's sets.
pub fn bake_map(ground: &MapGround, at: &Placement, out: &mut ContinentSquares) {
    let play = playable(&ground.path, &ground.gates);
    let (mut mine, mut glitched, mut any) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for (_, _, id) in all_traps(&ground.path) {
        let Some((_, t)) = ground.path.trapezoid(id) else {
            continue;
        };
        let (open, gated) = (play.open.contains(&id), play.gated.contains(&id));
        trapezoid_squares(t, at, |sq| {
            any.insert(sq);
            if open {
                glitched.insert(sq);
            }
            if gated {
                mine.insert(sq);
            }
        });
    }
    let dilate = |src: &BTreeSet<Square>, dst: &mut BTreeSet<Square>| {
        for &(cx, cy) in src {
            for dy in -MASK_RADIUS..=MASK_RADIUS {
                for dx in -MASK_RADIUS..=MASK_RADIUS {
                    let sq = (cx + dx, cy + dy);
                    if at.creditable(sq) {
                        dst.insert(sq);
                    }
                }
            }
        }
    };
    dilate(&mine, &mut out.creditable);
    dilate(&glitched, &mut out.creditable_glitched);
    dilate(&any, &mut out.creditable_any);
    out.standable.extend(mine);
    out.standable_glitched.extend(glitched);
    out.standable_any.extend(any);
    out.maps += 1;
}

/// What the bake did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BakeStats {
    /// Maps on the world map.
    pub on_world_map: u32,
    /// Of those, with no map file.
    pub no_file: u32,
    /// Of those, whose file gave no ground.
    pub load_failed: u32,
    /// Of those, with an empty world-map rect (not placed: skipped).
    pub no_rect: u32,
    /// Maps baked.
    pub baked: u32,
}

/// The whole bake: per continent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bake {
    /// By continent.
    pub continents: BTreeMap<u32, ContinentSquares>,
    /// Counts.
    pub stats: BakeStats,
}

/// `StartBake` + `StepBake`: every map id ≥ 1 of `zones` on the world map,
/// its file from `files` (map id → file id), read by `fetch`.
pub fn bake(
    zones: &[ZoneMapData],
    files: &BTreeMap<u32, u32>,
    fetch: &mut dyn FnMut(u32) -> Option<Vec<u8>>,
) -> Bake {
    let mut out = Bake::default();
    for (m, zone) in zones.iter().enumerate().skip(1) {
        if zone.flags & FLAG_HIDDEN != 0 {
            continue;
        }
        out.stats.on_world_map += 1;
        let zone_rect = world_map_bounds(zone);
        if zone_rect.x1 <= zone_rect.x0 || zone_rect.y1 <= zone_rect.y0 {
            out.stats.no_rect += 1;
            continue;
        }
        let Some(&file) = u32::try_from(m).ok().and_then(|m| files.get(&m)) else {
            out.stats.no_file += 1;
            continue;
        };
        let Some(ground) = fetch(file).as_deref().and_then(map_ground) else {
            out.stats.load_failed += 1;
            continue;
        };
        let at = Placement {
            zone: zone_rect,
            game: ground.rect,
        };
        bake_map(&ground, &at, out.continents.entry(zone.world).or_default());
        out.stats.baked += 1;
    }
    out
}

/// A square set as a bit grid (`CartographyData::Mask`): row-major, LSB
/// first, `(x0, y0)` the top-left square.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    /// Left square.
    pub x0: i32,
    /// Top square.
    pub y0: i32,
    /// Width in squares.
    pub width: i32,
    /// Height in squares.
    pub height: i32,
    /// `⌈width · height / 8⌉` bytes.
    pub bits: Vec<u8>,
}

impl Mask {
    /// The set's bounding grid; an empty set is the empty mask.
    #[must_use]
    pub fn from_squares(set: &BTreeSet<Square>) -> Self {
        let (Some(x0), Some(x1)) = (set.iter().map(|s| s.0).min(), set.iter().map(|s| s.0).max())
        else {
            return Self::default();
        };
        let y0 = set.iter().map(|s| s.1).min().unwrap_or(0);
        let y1 = set.iter().map(|s| s.1).max().unwrap_or(0);
        // A set wider or taller than the cache reads back (an outlying square
        // from malformed ground) is dropped: kept, it would be re-baked on
        // every start, and two squares at the `i32` ends overflow the side.
        let side = |lo: i32, hi: i32| i64::from(hi) - i64::from(lo) + 1;
        let (width, height) = (side(x0, x1), side(y0, y1));
        let sides = 1..=i64::from(MAX_MASK_SIDE);
        if !sides.contains(&width) || !sides.contains(&height) {
            tracing::warn!(width, height, "cartography mask past MAX_MASK_SIDE dropped");
            return Self::default();
        }
        let (width, height) = (width as i32, height as i32);
        let mut bits = vec![0u8; (width as usize * height as usize).div_ceil(8)];
        for &(cx, cy) in set {
            let bit = (cy - y0) as usize * width as usize + (cx - x0) as usize;
            if let Some(b) = bits.get_mut(bit >> 3) {
                *b |= 1 << (bit & 7);
            }
        }
        Self {
            x0,
            y0,
            width,
            height,
            bits,
        }
    }

    /// Whether square `(cx, cy)` is set (outside: no).
    #[must_use]
    pub fn get(&self, (cx, cy): Square) -> bool {
        let (lx, ly) = (cx - self.x0, cy - self.y0);
        if lx < 0 || ly < 0 || lx >= self.width || ly >= self.height {
            return false;
        }
        let bit = ly as usize * self.width as usize + lx as usize;
        self.bits
            .get(bit >> 3)
            .is_some_and(|b| b >> (bit & 7) & 1 != 0)
    }

    /// The set squares.
    #[must_use]
    pub fn squares(&self) -> BTreeSet<Square> {
        (0..self.height)
            .flat_map(|ly| (0..self.width).map(move |lx| (self.x0 + lx, self.y0 + ly)))
            .filter(|&sq| self.get(sq))
            .collect()
    }
}

/// One continent's masks, the cache's and the overlay's form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContinentMasks {
    /// The continent id.
    pub continent: u32,
    /// See [`ContinentSquares`].
    pub standable: Mask,
    /// See [`ContinentSquares`].
    pub creditable: Mask,
    /// See [`ContinentSquares`].
    pub standable_glitched: Mask,
    /// See [`ContinentSquares`].
    pub creditable_glitched: Mask,
    /// See [`ContinentSquares`].
    pub standable_any: Mask,
    /// See [`ContinentSquares`].
    pub creditable_any: Mask,
}

impl ContinentMasks {
    /// The masks of `squares`.
    #[must_use]
    pub fn new(continent: u32, s: &ContinentSquares) -> Self {
        Self {
            continent,
            standable: Mask::from_squares(&s.standable),
            creditable: Mask::from_squares(&s.creditable),
            standable_glitched: Mask::from_squares(&s.standable_glitched),
            creditable_glitched: Mask::from_squares(&s.creditable_glitched),
            standable_any: Mask::from_squares(&s.standable_any),
            creditable_any: Mask::from_squares(&s.creditable_any),
        }
    }

    fn masks(&self) -> [&Mask; 6] {
        [
            &self.standable,
            &self.creditable,
            &self.standable_glitched,
            &self.creditable_glitched,
            &self.standable_any,
            &self.creditable_any,
        ]
    }
}

/// The cache file's magic and version.
const CACHE_MAGIC: &[u8; 4] = b"ECB1";

/// The cache file: `ECB1`, the `key` (`u64`, the caller's per-archive
/// stamp), the continent count (`u32`), then per continent its id and six
/// masks, each `x0, y0, width, height` (`i32`) and its bytes. Little endian.
#[must_use]
pub fn encode(key: u64, continents: &[ContinentMasks]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&key.to_le_bytes());
    out.extend_from_slice(&(continents.len() as u32).to_le_bytes());
    for c in continents {
        out.extend_from_slice(&c.continent.to_le_bytes());
        for m in c.masks() {
            for v in [m.x0, m.y0, m.width, m.height] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&m.bits);
        }
    }
    out
}

/// [`encode`]'s inverse; `None` on a wrong magic or `key`, a truncation, a
/// mask past [`MAX_MASK_SIDE`], or more than [`MAX_CONTINENTS`].
#[must_use]
pub fn decode(bytes: &[u8], key: u64) -> Option<Vec<ContinentMasks>> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = bytes.get(at..at.checked_add(n)?)?;
        at += n;
        Some(s)
    };
    if take(4)? != CACHE_MAGIC {
        return None;
    }
    let u64_at = |s: &[u8]| s.try_into().ok().map(u64::from_le_bytes);
    if u64_at(take(8)?)? != key {
        return None;
    }
    let u32_at = |s: &[u8]| s.try_into().ok().map(u32::from_le_bytes);
    let count = usize::try_from(u32_at(take(4)?)?).ok()?;
    if count > MAX_CONTINENTS {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let continent = u32_at(take(4)?)?;
        let mut mask = || -> Option<Mask> {
            let mut v = [0i32; 4];
            for x in &mut v {
                *x = i32::from_le_bytes(take(4)?.try_into().ok()?);
            }
            let [x0, y0, width, height] = v;
            if !(0..=MAX_MASK_SIDE).contains(&width) || !(0..=MAX_MASK_SIDE).contains(&height) {
                return None;
            }
            let n = (width as usize * height as usize).div_ceil(8);
            Some(Mask {
                x0,
                y0,
                width,
                height,
                bits: take(n)?.to_vec(),
            })
        };
        let standable = mask()?;
        let creditable = mask()?;
        let standable_glitched = mask()?;
        let creditable_glitched = mask()?;
        let standable_any = mask()?;
        let creditable_any = mask()?;
        out.push(ContinentMasks {
            continent,
            standable,
            creditable,
            standable_glitched,
            creditable_glitched,
            standable_any,
            creditable_any,
        });
    }
    Some(out)
}

/// The per-archive cache key: the file's length and modification time
/// (seconds), so a patched archive bakes again.
#[must_use]
pub fn dat_key(dat: &std::path::Path) -> Option<u64> {
    let meta = std::fs::metadata(dat).ok()?;
    let secs = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(meta.len().rotate_left(32) ^ secs)
}

/// The cache file in `cache_dir` (`crate::setup::cache::cache_dir`).
#[must_use]
pub fn cache_path(cache_dir: &std::path::Path) -> std::path::PathBuf {
    cache_dir.join("cartography-bake.bin")
}

/// The masks from the cache when its key matches, else a fresh bake
/// (written back; a failed write is only logged) and how long it took.
pub fn load_or_bake(
    cache_dir: &std::path::Path,
    key: u64,
    run: impl FnOnce() -> Bake,
) -> (Vec<ContinentMasks>, Option<std::time::Duration>) {
    let path = cache_path(cache_dir);
    if let Some(masks) = std::fs::read(&path).ok().and_then(|b| decode(&b, key)) {
        return (masks, None);
    }
    let started = std::time::Instant::now();
    let b = run();
    let masks: Vec<ContinentMasks> = b
        .continents
        .iter()
        .map(|(&c, s)| ContinentMasks::new(c, s))
        .collect();
    let took = started.elapsed();
    tracing::info!(
        ?took,
        baked = b.stats.baked,
        no_file = b.stats.no_file,
        failed = b.stats.load_failed,
        "cartography: continent bake"
    );
    let write = std::fs::create_dir_all(cache_dir)
        .and_then(|()| std::fs::write(&path, encode(key, &masks)));
    if let Err(error) = write {
        tracing::warn!(%error, "cartography: bake cache not written");
        tracing::debug!(path = %path.display(), "cartography: the bake cache's file");
    }
    (masks, Some(took))
}

#[cfg(test)]
mod tests;
