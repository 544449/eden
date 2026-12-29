//!GWToolbox's navmesh overlay (the Pathfinding window's "Navmesh overlay",
//!off). Every walkable cell's edges near the player lie on the ground as thin
//!lines: a **wall** (an edge nothing walkable meets) in the wall colour, a
//!**connection** (an edge shared with the next cell, on its plane or through a
//!portal to another plane) in the connection colour, each in its "other planes"
//!colour off the ground plane. The rules are here and pure; the host drapes the
//!edges and draws them (`eden-cli maps_hud/navmesh_overlay.rs`).
//!
//! | Here | GWToolbox (`PathfindingWindow.cpp`, `NavMesh.cpp`, `GameWorldRenderer.cpp`) |
//! |---|---|
//! | [`edges`] | `NavMesh::DebugExtractEdges` over the cells' own links (no Detour mesh) |
//! | [`NavmeshOverlayPrefs`] | `draw_navmesh_overlay`, `navmesh_sample_spacing`, the four colours |
//! | [`NavmeshOverlayPrefs::argb`] | `UpdateNavmeshOverlay`'s `edge_color` |
//! | [`near`] | its draw-range filter: an edge whose start is within the render distance |
//! | [`REBUILD_DISTANCE`] | its 600-unit move before the list is rebuilt |
//! | [`sample_count`] | `StepNavmeshBatchBuild`'s `steps`: one sample every spacing units |
//! | [`MIN_EDGE`] | `push_line`'s 2-unit minimum |
//!
//! Source: transcribed from GWToolbox++
//! `GWToolboxdll/Windows/Pathfinding/PathfindingWindow.cpp`, `NavMesh.cpp` and
//! `GWToolboxdll/Widgets/Minimap/GameWorldRenderer.cpp` (727a07bbb).

use std::collections::HashSet;

use eden_assets::map::Trapezoid;
use eden_pathing::PathMap;

/// `navmesh_sample_spacing` (5), game units.
pub const SPACING_DEFAULT: u32 = 5;
/// Its `DragFloat` range, 1..100.
pub const SPACING_RANGE: (u32, u32) = (1, 100);
/// `navmesh_wall_color` (`0xC0FF3030`).
pub const WALL_DEFAULT: u32 = 0xC0FF_3030;
/// `navmesh_wall_color_hi` (`0xC0FF30FF`).
pub const WALL_HI_DEFAULT: u32 = 0xC0FF_30FF;
/// `navmesh_connection_color` (`0x6030FF30`).
pub const CONNECTION_DEFAULT: u32 = 0x6030_FF30;
/// `navmesh_connection_color_hi` (`0x6030C0FF`).
pub const CONNECTION_HI_DEFAULT: u32 = 0x6030_C0FF;
/// The player's move, in game units, before the drawn edges are picked
/// again.
pub const REBUILD_DISTANCE: f32 = 600.0;
/// The shortest edge drawn, game units.
pub const MIN_EDGE: f32 = 2.0;

/// The overlay's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavmeshOverlayPrefs {
    /// `draw_navmesh_overlay`.
    pub enabled: bool,
    /// `navmesh_sample_spacing`, game units.
    pub sample_spacing: u32,
    /// `navmesh_wall_color`, `0xAARRGGBB`.
    pub wall: u32,
    /// `navmesh_wall_color_hi`.
    pub wall_hi: u32,
    /// `navmesh_connection_color`.
    pub connection: u32,
    /// `navmesh_connection_color_hi`.
    pub connection_hi: u32,
    /// The In-game rendering module on (`EdenPref::WorldRendererModule`):
    /// off, nothing is drawn in the game world (the world map's edges stay).
    pub in_world: bool,
    /// `navmesh_world_map_line_width`'s value, the float's bits
    /// ([`Self::world_width`]).
    pub world_width_bits: u32,
    /// Its unit is pixels.
    pub world_width_pixels: bool,
}

impl Default for NavmeshOverlayPrefs {
    fn default() -> Self {
        Self {
            in_world: true,
            enabled: false,
            sample_spacing: SPACING_DEFAULT,
            wall: WALL_DEFAULT,
            wall_hi: WALL_HI_DEFAULT,
            connection: CONNECTION_DEFAULT,
            connection_hi: CONNECTION_HI_DEFAULT,
            world_width_bits: 1.0_f32.to_bits(),
            world_width_pixels: true,
        }
    }
}

impl NavmeshOverlayPrefs {
    /// The world map's line width (`navmesh_world_map_line_width`, one
    /// pixel by default).
    #[must_use]
    pub fn world_width(&self) -> crate::maps::line_width::LineWidth {
        crate::maps::line_width::LineWidth::from_prefs(
            self.world_width_bits,
            self.world_width_pixels,
        )
    }

    /// An edge's colour, `0xAARRGGBB`: wall or connection, on the ground
    /// plane (0) or another.
    #[must_use]
    pub const fn argb(&self, edge: &Edge) -> u32 {
        match (edge.wall, edge.plane != 0) {
            (true, false) => self.wall,
            (true, true) => self.wall_hi,
            (false, false) => self.connection,
            (false, true) => self.connection_hi,
        }
    }
}

/// One edge of a cell, in game x / y on its plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    /// One end.
    pub a: [f32; 2],
    /// The other.
    pub b: [f32; 2],
    /// The plane of the cell it came from.
    pub plane: u32,
    /// Nothing walkable meets it.
    pub wall: bool,
}

/// A side's ends rounded to whole units, with its plane: the key two cells
/// sharing that side meet on.
type SideKey = [i64; 5];

#[allow(
    clippy::cast_possible_truncation,
    reason = "game coordinates, well inside i64"
)]
fn side_key(bottom: [f32; 2], top: [f32; 2], plane: u32) -> SideKey {
    let r = |v: f32| v.round() as i64;
    [
        r(bottom[0]),
        r(bottom[1]),
        r(top[0]),
        r(top[1]),
        i64::from(plane),
    ]
}

fn left_side(t: &Trapezoid) -> ([f32; 2], [f32; 2]) {
    ([t.x_bottom_left, t.y_bottom], [t.x_top_left, t.y_top])
}

fn right_side(t: &Trapezoid) -> ([f32; 2], [f32; 2]) {
    ([t.x_bottom_right, t.y_bottom], [t.x_top_right, t.y_top])
}

/// The parts of `[lo, hi]` the `spans` cover and do not, each run in
/// order: `(from, to, covered)`.
fn split_span(lo: f32, hi: f32, spans: &mut [(f32, f32)]) -> Vec<(f32, f32, bool)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut cur = lo;
    for &(s_lo, s_hi) in spans.iter() {
        let (c_lo, c_hi) = (s_lo.max(lo), s_hi.min(hi));
        if c_hi <= c_lo {
            continue;
        }
        if c_lo > cur {
            out.push((cur, c_lo, false));
        }
        if c_hi > cur {
            out.push((cur.max(c_lo), c_hi, true));
        }
        cur = cur.max(c_hi);
    }
    if cur < hi {
        out.push((cur, hi, false));
    }
    out
}

/// Every cell's edges on `map`, walls and connections, each connection
/// once. A side (left / right) is a connection where its portal leads to a
/// paired portal or a cell of the same plane has the same side facing it; a
/// bottom / top edge is a connection where the cells linked across it
/// cover it, a wall where they do not. A shared bottom / top edge is drawn
/// from the cell above it, a shared side from the cell to its right, a
/// portal side from the lower plane.
#[must_use]
pub fn edges(map: &PathMap) -> Vec<Edge> {
    let planes = &map.chunk().planes;
    let mut lefts: HashSet<SideKey> = HashSet::new();
    let mut rights: HashSet<SideKey> = HashSet::new();
    for (p, plane) in (0u32..).zip(planes) {
        for t in &plane.trapezoids {
            let (b, top) = left_side(t);
            lefts.insert(side_key(b, top, p));
            let (b, top) = right_side(t);
            rights.insert(side_key(b, top, p));
        }
    }
    let mut out = Vec::new();
    let mut push = |a: [f32; 2], b: [f32; 2], plane: u32, wall: bool| {
        if (b[0] - a[0]).hypot(b[1] - a[1]) > MIN_EDGE {
            out.push(Edge { a, b, plane, wall });
        }
    };
    for (p, plane) in (0u32..).zip(planes) {
        // The plane a side's portal leads to, when the portal is paired.
        let portal_to = |index: Option<u16>| {
            let (portal, pair) = map.portal(p, index?)?;
            pair.map(|_| u32::from(portal.neighbour_plane))
        };
        for t in &plane.trapezoids {
            for (left, (b, top)) in [(true, left_side(t)), (false, right_side(t))] {
                let facing = if left { &rights } else { &lefts };
                let portal = portal_to(if left {
                    t.left_portal()
                } else {
                    t.right_portal()
                });
                if let Some(other) = portal {
                    if p < other {
                        push(b, top, p, false);
                    }
                } else if facing.contains(&side_key(b, top, p)) {
                    if left {
                        push(b, top, p, false);
                    }
                } else {
                    push(b, top, p, true);
                }
            }
            let linked = |links: [Option<u32>; 2], top_edge: bool| {
                links
                    .into_iter()
                    .flatten()
                    .filter_map(|i| plane.trapezoids.get(usize::try_from(i).ok()?))
                    .map(|n| {
                        if top_edge {
                            (n.x_bottom_left, n.x_bottom_right)
                        } else {
                            (n.x_top_left, n.x_top_right)
                        }
                    })
                    .collect::<Vec<_>>()
            };
            let mut below = linked(t.below(), false);
            for (x0, x1, covered) in split_span(t.x_bottom_left, t.x_bottom_right, &mut below) {
                push([x0, t.y_bottom], [x1, t.y_bottom], p, !covered);
            }
            let mut above = linked(t.above(), true);
            for (x0, x1, covered) in split_span(t.x_top_left, t.x_top_right, &mut above) {
                if !covered {
                    push([x0, t.y_top], [x1, t.y_top], p, true);
                }
            }
        }
    }
    out
}

/// The edges whose first end is within `range` of `at` (x / y).
pub fn near(edges: &[Edge], at: [f32; 2], range: f32) -> impl Iterator<Item = &Edge> {
    let r2 = range * range;
    edges.iter().filter(move |e| {
        let (dx, dy) = (at[0] - e.a[0], at[1] - e.a[1]);
        dx * dx + dy * dy <= r2
    })
}

/// How many steps an edge of `length` is sampled in: one every `spacing`
/// units, at least one.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 1..=1_000_000 first"
)]
pub fn sample_count(length: f32, spacing: u32) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "1..=100")]
    let spacing = spacing.max(1) as f32;
    if !length.is_finite() {
        return 0;
    }
    (length / spacing).clamp(1.0, 1_000_000.0) as u32
}

#[cfg(test)]
mod tests;
