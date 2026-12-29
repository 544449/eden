//! The Vanquish overlay's drawing, through the pathing map's helper types only
//! (`crate::maps::pathing_overlay::draw::PathingDraw`, drawn by eden-ui
//! `game/pathing::items`) - no second draw path.
//!
//! - [`static_draw`]: the grid's image as one textured quad (the helper's
//!   ground: `ground_uv` + the image the host registers), the inaccessible
//!   frame round it, the walkable border and the frontier as 1-unit outline
//!   segments; game units, projected by the surface with [`projected`].
//! - [`markers`]: the tracked foes as teardrops (an outline one, then the
//!   fill) and the compass-range ring, in **frame** units after projection so
//!   they keep their pixel size at any zoom (GWToolbox rebuilds them per zoom).
//!
//! | here | `VanquishMapOverlayWidget.cpp` (`upstream/dev` `9d5777f14`) |
//! |---|---|
//! | [`VanquishColours`] defaults | `.h` `Settings` |
//! | the frame: four quads 5 x the grid's extent | `BuildStaticGeometryVertices` `:283-288` |
//! | teardrop radius = size px, outline + 1 px | `:759-777` |
//! | the ring: 5000, 64 segments | `:115`, `:780-783` |
//!
//! Source: colours and sizes from GWToolbox++
//! `Widgets/VanquishMapOverlayWidget.{h,cpp}`.

use super::grid::{CELL, ExploreGrid};
use super::{COMPASS_RANGE, FoeState, VanquishTracker};
use crate::maps::pathing_overlay::draw::{PathingDraw, rgba};

/// The overlay's colours (`0xAARRGGBB`) and marker size: GWToolbox's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VanquishColours {
    /// `vq_color_inaccessible` `(0, 0, 0, 190)`.
    pub inaccessible: u32,
    /// `vq_color_fog_unexplored` `(0, 0, 0, 140)`.
    pub fog: u32,
    /// `vq_color_border` `(200, 220, 255, 160)`.
    pub border: u32,
    /// `vq_color_frontier` `(255, 200, 50, 200)`.
    pub frontier: u32,
    /// `vq_color_compass` `(180, 220, 255, 100)`.
    pub compass: u32,
    /// `vq_color_enemy_alive` `(70, 130, 255, 255)`.
    pub alive: u32,
    /// `vq_color_enemy_stale` `(255, 180, 50, 180)`.
    pub stale: u32,
    /// `vq_color_enemy_outline` `(0, 0, 0, 200)`.
    pub outline: u32,
    /// `vq_enemy_marker_size`, frame units (3-20).
    pub marker_size: f32,
}

impl Default for VanquishColours {
    fn default() -> Self {
        Self {
            inaccessible: 0xBE00_0000,
            fog: 0x8C00_0000,
            border: 0xA0C8_DCFF,
            frontier: 0xC8FF_C832,
            compass: 0x64B4_DCFF,
            alive: 0xFF46_82FF,
            stale: 0xB4FF_B432,
            outline: 0xC800_0000,
            marker_size: 9.0,
        }
    }
}

impl VanquishColours {
    /// The grid image's colours.
    #[must_use]
    pub const fn grid(&self) -> super::grid::GridColours {
        super::grid::GridColours {
            inaccessible: self.inaccessible,
            fog: self.fog,
            blocked: super::grid::GridColours::BLOCKED,
        }
    }
}

/// Two triangles over `[x0, y0, x1, y1]`.
fn quad(r: [f32; 4]) -> [[f32; 2]; 6] {
    [
        [r[0], r[1]],
        [r[2], r[1]],
        [r[0], r[3]],
        [r[0], r[3]],
        [r[2], r[1]],
        [r[2], r[3]],
    ]
}

/// The grid's static layer in game units: the image quad (the helper's
/// textured ground), the inaccessible frame, the border and the frontier.
#[must_use]
pub fn static_draw(grid: &ExploreGrid, colours: &VanquishColours) -> PathingDraw {
    let mut out = PathingDraw {
        flat: [0, 0, 0, 0],
        ..PathingDraw::default()
    };
    if grid.w == 0 || grid.h == 0 {
        return out;
    }
    #[allow(clippy::cast_precision_loss, reason = "lattice indices and sizes")]
    let r = [
        grid.x0 as f32 * CELL,
        grid.y0 as f32 * CELL,
        (grid.x0 as f32 + grid.w as f32) * CELL,
        (grid.y0 as f32 + grid.h as f32) * CELL,
    ];
    for p in quad(r) {
        out.fill.push(p);
        out.fill_rgba.push([0xff; 4]);
        out.ground_uv.push(grid.uv(p));
    }
    out.ground_len = out.fill.len();
    let ext = (r[2] - r[0]).max(r[3] - r[1]) * 5.0;
    let frame = [
        [r[0] - ext, r[1] - ext, r[2] + ext, r[1]],
        [r[0] - ext, r[3], r[2] + ext, r[3] + ext],
        [r[0] - ext, r[1], r[0], r[3]],
        [r[2], r[1], r[2] + ext, r[3]],
    ];
    let inaccessible = rgba(colours.inaccessible);
    for q in frame {
        for p in quad(q) {
            out.fill.push(p);
            out.fill_rgba.push(inaccessible);
        }
    }
    for (segments, colour) in [
        (grid.border(), colours.border),
        (grid.frontier(), colours.frontier),
    ] {
        out.outline_rgba
            .extend(std::iter::repeat_n(rgba(colour), segments.len()));
        out.outline.extend(segments);
    }
    out
}

/// `d` with every point through `f` (a surface's projection).
#[must_use]
pub fn projected(d: &PathingDraw, f: &dyn Fn([f32; 2]) -> [f32; 2]) -> PathingDraw {
    PathingDraw {
        shadow: d.shadow.iter().map(|&p| f(p)).collect(),
        fill: d.fill.iter().map(|&p| f(p)).collect(),
        outline: d.outline.iter().map(|s| s.map(f)).collect(),
        ..d.clone()
    }
}

/// The points of one teardrop: a fan round `c` of radius `r`, its tip
/// `1.8 r` along `dir` (unit, frame units).
fn teardrop(c: [f32; 2], r: f32, dir: [f32; 2], colour: [u8; 4], out: &mut PathingDraw) {
    const SEGMENTS: u16 = 12;
    let step = std::f32::consts::TAU / f32::from(SEGMENTS);
    let tip = [c[0] + dir[0] * r * 1.8, c[1] + dir[1] * r * 1.8];
    let rim = |k: u16| {
        let (s, co) = (step * f32::from(k)).sin_cos();
        [c[0] + co * r, c[1] + s * r]
    };
    for k in 0..SEGMENTS {
        for p in [c, rim(k), rim(k.saturating_add(1))] {
            out.fill.push(p);
            out.fill_rgba.push(colour);
        }
    }
    // The point: a triangle from the tip to the rim across the direction.
    let side = [-dir[1] * r, dir[0] * r];
    for p in [
        tip,
        [c[0] + side[0], c[1] + side[1]],
        [c[0] - side[0], c[1] - side[1]],
    ] {
        out.fill.push(p);
        out.fill_rgba.push(colour);
    }
}

/// The foes' markers and the compass ring in frame units: `place` takes a
/// game point to the frame; `player` the controlled character's game
/// position (the ring's centre); `px` one pixel in `place`'s units (the
/// outline teardrop's margin: 1.0 in frame units, `1 / side` on the
/// compass's normalised canvas).
#[must_use]
pub fn markers(
    tracker: &VanquishTracker,
    place: &dyn Fn([f32; 2]) -> [f32; 2],
    player: Option<[f32; 2]>,
    colours: &VanquishColours,
    px: f32,
) -> PathingDraw {
    let mut out = PathingDraw::default();
    let r = colours.marker_size;
    for foe in tracker.foes().values() {
        let c = place(foe.pos);
        let ahead = place([
            foe.pos[0] + foe.facing.cos() * 100.0,
            foe.pos[1] + foe.facing.sin() * 100.0,
        ]);
        let (dx, dy) = (ahead[0] - c[0], ahead[1] - c[1]);
        let len = dx.hypot(dy);
        let dir = if len > f32::EPSILON {
            [dx / len, dy / len]
        } else {
            [0.0, 1.0]
        };
        let fill = if foe.state == FoeState::Stale {
            colours.stale
        } else {
            colours.alive
        };
        teardrop(c, r + px, dir, rgba(colours.outline), &mut out);
        teardrop(c, r, dir, rgba(fill), &mut out);
    }
    if let Some(p) = player {
        const RING: u16 = 64;
        let centre = place(p);
        let edge = place([p[0] + COMPASS_RANGE, p[1]]);
        let radius = (edge[0] - centre[0]).hypot(edge[1] - centre[1]);
        let step = std::f32::consts::TAU / f32::from(RING);
        let at = |k: u16| {
            let (s, c) = (step * f32::from(k)).sin_cos();
            [centre[0] + c * radius, centre[1] + s * radius]
        };
        for k in 0..RING {
            out.outline.push([at(k), at(k.saturating_add(1))]);
            out.outline_rgba.push(rgba(colours.compass));
        }
    }
    out
}
