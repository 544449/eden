//! The map surfaces' coordinate frames and the pure transforms between them
//! game world ↔ world map, game
//! world ↔ compass canvas, the compass camera basis and terrain texture
//! transform, stroke knots, the mission-map zoom and pan clamp, and the
//! world-map zoom-blend view rect.
//!
//! # Axes
//!
//! Never named after compass points: nothing here needs to know which way game `+Y` points. What is
//! fixed is the relation: world-map `y` grows as game `y` shrinks.
//!
//! # Precision
//!
//! Every step is one single-precision `f32` operation in the client's order, never `mul_add`, so
//! the results match bit for bit. Every `u32` → `float` is `u32 as f32`. Each NaN outcome below is
//! the client's, stated at its site; a predicate is written so Rust's `NaN` comparison gives the
//! same branch.

// The client's arithmetic, operation for operation.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use eden_compat::table_math::{f32_to_i32, table_inv_sqrt};

/// Game units per world-map unit (and per terrain cell).
pub const WORLD_MAP_UNIT: f32 = 96.0;

/// The compass canvas's world span `R = 4500 / 0.40625`: one normalised canvas unit in game units.
pub const COMPASS_SPAN: f32 = 11_076.923;

/// `1 / R`, as the compass multiplies by it.
pub const COMPASS_INV_SPAN: f32 = 9.027_777_6e-5;

/// The visible radius on the normalised canvas, `13/32`.
pub const COMPASS_RIM: f32 = 0.406_25;

/// `COMPASS_RIM²`, what the visibility test compares against.
pub const COMPASS_RIM_SQ: f32 = 0.165_039_06;

/// The visible radius in game units: `COMPASS_SPAN × COMPASS_RIM`.
pub const COMPASS_REACH: f32 = 4500.0;

/// The compass terrain buffer's side in texels, one per terrain cell: `ceil(9000/96) + 32` rounded
/// up to a power of two.
pub const COMPASS_TERRAIN_DIM: u32 = 128;

/// A camera vector is accepted only when `x² + y²` exceeds this.
pub const CAMERA_MIN_LEN_SQ: f32 = 0.001;

/// The mission-map zoom bounds (`1.0` and `3.5`).
pub const ZOOM_MIN: f32 = 1.0;
/// See [`ZOOM_MIN`].
pub const ZOOM_MAX: f32 = 3.5;

/// A game-world position, 1 game unit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GamePos {
    /// Game `x`.
    pub x: f32,
    /// Game `y`.
    pub y: f32,
}

/// A world-map position, 96 game units, `y` opposite to game `y`.
/// The mission map and the world map share it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldMapPos {
    /// World-map `x`, grows with game `x`.
    pub x: f32,
    /// World-map `y`, grows as game `y` shrinks.
    pub y: f32,
}

/// A position on the compass canvas, normalised: `(0.5, 0.5)` is the
/// viewpoint and the visible disc has radius [`COMPASS_RIM`]. The client
/// multiplies `u` by the canvas width and `v` by its height;
/// the draw hook does that.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompassCanvas {
    /// Across the canvas width.
    pub u: f32,
    /// Across the canvas height.
    pub v: f32,
}

/// A stroke knot as it travels in `CtoS 43` / `StoC 145`: absolute game
/// position over 96, signed 16-bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KnotPos {
    /// Game `x / 96`.
    pub x: i16,
    /// Game `y / 96`.
    pub y: i16,
}

/// `Rect4u {x0, y0, x1, y1}`, world-map units: a zone's rect from
/// The mission data table, a continent's bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect4u {
    /// Left.
    pub x0: u32,
    /// Lower `y` bound.
    pub y0: u32,
    /// Right.
    pub x1: u32,
    /// Upper `y` bound.
    pub y1: u32,
}

/// `Rect4f {x0, y0, x1, y1}`: the loaded map's game rect,
/// a canvas rect in frame units, or a world-map view rect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect4f {
    /// Left.
    pub x0: f32,
    /// Lower `y` bound.
    pub y0: f32,
    /// Right.
    pub x1: f32,
    /// Upper `y` bound.
    pub y1: f32,
}

/// The compass rotation `(c, s)` = `(x, y)`, the basis every compass model is
/// updated with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompassBasis {
    /// `c`.
    pub x: f32,
    /// `s`.
    pub y: f32,
}

impl CompassBasis {
    /// The basis while the rotation is locked: `(0, 1)`, the identity.
    pub const LOCKED: Self = Self { x: 0.0, y: 1.0 };
}

/// The camera facing: the camera vector normalised in 2D, kept across frames
/// whose camera vector is too short.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompassFacing {
    /// `x`.
    pub x: f32,
    /// `y`.
    pub y: f32,
}

impl CompassFacing {
    /// The initial facing, `(0, 1)`.
    pub const INITIAL: Self = Self { x: 0.0, y: 1.0 };

    /// One frame's update from the camera vector's `x`, `y`:
    /// `len² = y·y + x·x`; if `len² > 0.001` the facing is
    /// `(x, y) · table_inv_sqrt(len²)` — the integer table
    /// ([`table_inv_sqrt`]), not `1/sqrt`
    /// — else `self`. The compare is ordered: NaN keeps `self`.
    #[must_use]
    pub fn update(self, camera_x: f32, camera_y: f32) -> Self {
        let len_sq = camera_y * camera_y + camera_x * camera_x;
        if len_sq > CAMERA_MIN_LEN_SQ {
            let k = table_inv_sqrt(len_sq);
            Self {
                x: camera_x * k,
                y: k * camera_y,
            }
        } else {
            self
        }
    }

    /// The basis the compass draws with: [`CompassBasis::LOCKED`] when the rotation is locked, else
    /// this facing.
    #[must_use]
    pub fn basis(self, rotation_locked: bool) -> CompassBasis {
        if rotation_locked {
            CompassBasis::LOCKED
        } else {
            CompassBasis {
                x: self.x,
                y: self.y,
            }
        }
    }
}

/// Game world → world map:
///
/// ```text
/// x = (p.x − map.x0) / 96 + zone.x0
/// y = (map.y1 − p.y) / 96 + zone.y0        // Y negated
/// ```
///
/// `zone` is the zone's world-map rect, from [`mission_world_rect`] — never
/// call this for a zone that has none; `map` is
/// the loaded map's game rect. Unless `zone.x1 > zone.x0`
/// and `zone.y1 > zone.y0` (unsigned), the result is `zone`'s origin and `p`
/// is not read.
#[must_use]
pub fn game_to_world_map(zone: Rect4u, map: Rect4f, p: GamePos) -> WorldMapPos {
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let origin = (zone.x0 as f32, zone.y0 as f32);
    if !(zone.x1 > zone.x0 && zone.y1 > zone.y0) {
        return WorldMapPos {
            x: origin.0,
            y: origin.1,
        };
    }
    WorldMapPos {
        x: (p.x - map.x0) / WORLD_MAP_UNIT + origin.0,
        y: (map.y1 - p.y) / WORLD_MAP_UNIT + origin.1,
    }
}

/// World map → game world:
/// `x = map.x0 + (wm.x − zone.x0)·96`, `y = map.y1 − (wm.y − zone.y0)·96`.
/// No rect check.
/// Callers take `zone` from the `Some` returned by [`mission_world_rect`]:
/// availability is checked before any transform.
#[must_use]
pub fn world_map_to_game(zone: Rect4u, map: Rect4f, wm: WorldMapPos) -> GamePos {
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let origin = (zone.x0 as f32, zone.y0 as f32);
    GamePos {
        x: map.x0 + (wm.x - origin.0) * WORLD_MAP_UNIT,
        y: map.y1 - (wm.y - origin.1) * WORLD_MAP_UNIT,
    }
}

/// A zone's world-map rect:
/// `a` and `b` are the mission's two rects, `mission_map` is the instance's
/// mission-map type. `0` takes `a` unless all four of its fields are zero, then
/// `b`; any other value takes `b` unless all-zero, then `a`.
///
/// **`None` when both are all-zero**: the zone has no world-map rect, so no mission map.
/// [`game_to_world_map`] over a zero rect would collapse every point onto `(0, 0)`; Eden reports
/// the state instead, so nothing transforms with it. A degenerate but non-zero rect is still
/// `Some`.
///
/// Assumed: mission-map type `0` is an outpost-type instance and selects rect
/// `a`; `1` is explorable and selects rect `b`.
#[must_use]
pub fn mission_world_rect(a: Rect4u, b: Rect4u, mission_map: u32) -> Option<Rect4u> {
    let zero = Rect4u::default();
    let rect = if mission_map == 0 {
        if a == zero { b } else { a }
    } else if b == zero {
        a
    } else {
        b
    };
    (rect != zero).then_some(rect)
}

/// Game world → compass canvas, per agent:
///
/// ```text
/// dx = (p.x − origin.x) · INV_SPAN;  dy = (p.y − origin.y) · INV_SPAN
/// if dx² + dy² > RIM²: culled
/// u = (s·dx − c·dy) + 0.5;  v = (s·dy + c·dx) + 0.5
/// ```
///
/// `None` when culled. The compare is the client's `>` and is ordered: a
/// point exactly on the rim is kept, and a NaN distance is kept too. The client's own `(u, v)` multiply by the canvas
/// width and height follows in the caller.
#[must_use]
pub fn world_to_compass(origin: GamePos, basis: CompassBasis, p: GamePos) -> Option<CompassCanvas> {
    let dx = (p.x - origin.x) * COMPASS_INV_SPAN;
    let dy = (p.y - origin.y) * COMPASS_INV_SPAN;
    if dx * dx + dy * dy > COMPASS_RIM_SQ {
        return None;
    }
    let (c, s) = (basis.x, basis.y);
    Some(CompassCanvas {
        u: (s * dx - c * dy) + 0.5,
        v: (s * dy + c * dx) + 0.5,
    })
}

/// Compass canvas → game world: with `u' = u − 0.5`, `v' = v − 0.5`,
/// `x = origin.x + (u'·s + v'·c)·R`, `y = origin.y + (v'·s − u'·c)·R`.
///
/// The basis and origin the drawing path passes are the client's own:
/// rotation locked, basis `(0, 1)`; no valid viewpoint agent, basis `(1, 0)`
/// and origin `(0, 0)`; otherwise the camera vector normalised by the
/// table inverse square root of `x² + y²` (`(x·k, k·y)`) on every call,
/// with **no** `0.001` threshold and no kept facing. The canvas must therefore not
/// reuse [`CompassFacing::basis`] for strokes: that one is the compass
/// dots' and keeps the previous facing for a degenerate
/// camera.
#[must_use]
pub fn compass_to_world(origin: GamePos, basis: CompassBasis, c: CompassCanvas) -> GamePos {
    let u = c.u - 0.5;
    let v = c.v - 0.5;
    let (bc, bs) = (basis.x, basis.y);
    GamePos {
        x: origin.x + (u * bs + v * bc) * COMPASS_SPAN,
        y: origin.y + (v * bs - u * bc) * COMPASS_SPAN,
    }
}

impl CompassCanvas {
    /// A frame position on the canvas `rect` → normalised canvas, as
    /// the client does it:
    /// `u = p.x / (x1 − x0)`, `v = (p.y − y0) / (y1 − y0)`. **`rect.x0` is not
    /// subtracted**: the client relies on `x0 == 0` and adding a target matches
    /// it from the other side, so it is reproduced, not fixed on one side only.
    #[must_use]
    pub fn from_frame(p: [f32; 2], rect: Rect4f) -> Self {
        Self {
            u: p[0] / (rect.x1 - rect.x0),
            v: (p[1] - rect.y0) / (rect.y1 - rect.y0),
        }
    }
}

/// The compass terrain's texture transform: three basis rows and a uniform scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompassTextureTransform {
    /// `U = {s, c, 0, (origin.x − map.x0) / (n·96)}`.
    pub u: [f32; 4],
    /// `V = {c, −s, 0, (map.y1 − origin.y) / (n·96)}`.
    pub v: [f32; 4],
    /// `W = {0, 0, 1, 0}`.
    pub w: [f32; 4],
    /// `4500 / (n·96)`.
    pub scale: f32,
}

/// The transform for `(origin, basis)` with `n` = [`COMPASS_TERRAIN_DIM`] (`n·96` is an integer
/// product, then `float`) and `map` the loaded map's game rect. The translation is
/// [`game_to_world_map`]'s formula over `n`, without the zone origin.
#[must_use]
pub fn compass_terrain_transform(
    origin: GamePos,
    basis: CompassBasis,
    map: Rect4f,
) -> CompassTextureTransform {
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let span = (COMPASS_TERRAIN_DIM * 96) as f32;
    let (c, s) = (basis.x, basis.y);
    CompassTextureTransform {
        u: [s, c, 0.0, (origin.x - map.x0) / span],
        v: [c, -s, 0.0, (map.y1 - origin.y) / span],
        w: [0.0, 0.0, 1.0, 0.0],
        scale: COMPASS_REACH / span,
    }
}

impl KnotPos {
    /// A game position → its knot: `f32_to_i32(p / 96)` per axis,
    /// then the wire's low 16 bits (`CtoS 43` packs
    /// `(u16)x | y << 16`; `StoC 145` sign-extends). Absolute,
    /// not relative to the player.
    #[must_use]
    pub fn from_game(p: GamePos) -> Self {
        #[allow(clippy::cast_possible_truncation, reason = "the wire's 16 bits")]
        let wire = |v: f32| f32_to_i32(v / WORLD_MAP_UNIT) as i16;
        Self {
            x: wire(p.x),
            y: wire(p.y),
        }
    }

    /// A knot → game position: `knot × 96.0`.
    #[must_use]
    pub fn to_game(self) -> GamePos {
        GamePos {
            x: f32::from(self.x) * WORLD_MAP_UNIT,
            y: f32::from(self.y) * WORLD_MAP_UNIT,
        }
    }
}

/// Which mission-map viewport a zoom or pan acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionViewport {
    /// The `U` window's viewport: its zoom is the stored one.
    Window,
    /// The world map's inset viewport (the only host that uses
    /// it): its zoom is the
    /// constant `1.0`.
    Inset,
}

impl MissionViewport {
    /// The viewport's zoom: `stored` for [`Self::Window`], `1.0` for
    /// [`Self::Inset`].
    #[must_use]
    pub fn zoom(self, stored: f32) -> f32 {
        match self {
            Self::Window => stored,
            Self::Inset => 1.0,
        }
    }

    /// The zoom to store after a step of `delta` (`±0.5` for the keys): `clamp_zoom(zoom() +
    /// delta)`. The base is the viewport's own zoom, so zoom-in on [`Self::Inset`] stores `1.5`
    /// whatever was stored before (the client's quirk).
    #[must_use]
    pub fn step_zoom(self, stored: f32, delta: f32) -> f32 {
        clamp_zoom(self.zoom(stored) + delta)
    }
}

/// The zoom clamp: `< 1.0 → 1.0`, then `> 3.5 → 3.5`
/// — six values reachable by the keys, `1.0 … 3.5` in steps of `0.5`. Both
/// compares are ordered, so NaN is stored unchanged.
#[must_use]
pub fn clamp_zoom(z: f32) -> f32 {
    let z = if z < ZOOM_MIN { ZOOM_MIN } else { z };
    if z > ZOOM_MAX { ZOOM_MAX } else { z }
}

/// The window viewport's centre for a requested `pos`,
/// per axis,
/// with `bounds` the pan bounds, `dims` the viewport size in world-map units at
/// zoom 1 and `zoom` from [`MissionViewport::zoom`]:
///
/// ```text
/// w = dims · (1/zoom)
/// if (float)(u32)(hi − lo) > w:  clamp: c = hi−w·0.5 > pos ? pos : hi−w·0.5;
///                                       c = lo+w·0.5 < c ? c : lo+w·0.5
/// else:                          (float)(u32)(lo + hi) · 0.5     // centred
/// ```
///
/// **A map smaller than the view is centred, not clamped.** The integer
/// subtraction and sum wrap as `u32`, as the client's do; the lower bound is
/// applied last, so it wins; a NaN `pos` gives the upper bound and a NaN
/// span centres (the client's ordered tests).
#[must_use]
pub fn clamp_view_centre(
    bounds: Rect4u,
    dims: [f32; 2],
    zoom: f32,
    pos: WorldMapPos,
) -> WorldMapPos {
    let inv = 1.0 / zoom;
    let axis = |lo: u32, hi: u32, dim: f32, p: f32| -> f32 {
        let w = dim * inv;
        #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
        let span = hi.wrapping_sub(lo) as f32;
        if span > w {
            let half = w * 0.5;
            #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
            let (low, high) = (lo as f32 + half, hi as f32 - half);
            let c = if high > p { p } else { high };
            if low < c { c } else { low }
        } else {
            #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
            let sum = lo.wrapping_add(hi) as f32;
            sum * 0.5
        }
    };
    WorldMapPos {
        x: axis(bounds.x0, bounds.x1, dims[0], pos.x),
        y: axis(bounds.y0, bounds.y1, dims[1], pos.y),
    }
}

/// The world map's focus clamp: [`clamp_view_centre`]'s clamp with the frame
/// size `[W, H]` as the window (no zoom divisor), per axis:
///
/// ```text
/// if (float)(u32)(hi − lo) > W:  c = lo+W·0.5 < p ? p : lo+W·0.5;     // lower first
///                                c = hi−W·0.5 > c ? c : hi−W·0.5      // upper last
/// else:                          (float)(u32)(lo + hi) · 0.5          // centred
/// ```
///
/// **The upper bound wins**, the reverse of [`clamp_view_centre`]: on a
/// rect whose lower bound passes its upper one the result is the upper
/// bound. A NaN focus keeps the lower bound, which the upper bound then
/// caps; a NaN span centres. Whether the scroll target is overwritten as well
/// is state, not arithmetic, and is the caller's.
#[must_use]
pub fn clamp_focus(bounds: Rect4u, frame: [f32; 2], focus: WorldMapPos) -> WorldMapPos {
    let axis = |lo: u32, hi: u32, window: f32, p: f32| -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
        let span = hi.wrapping_sub(lo) as f32;
        if span > window {
            let half = window * 0.5;
            #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
            let (low, high) = (lo as f32 + half, hi as f32 - half);
            let c = if low < p { p } else { low };
            if high > c { c } else { high }
        } else {
            #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
            let sum = lo.wrapping_add(hi) as f32;
            sum * 0.5
        }
    };
    WorldMapPos {
        x: axis(bounds.x0, bounds.x1, frame[0], focus.x),
        y: axis(bounds.y0, bounds.y1, frame[1], focus.y),
    }
}

/// The world map's view rect for zoom blend `t` (`0` zoomed out, `1` in),
/// `focus`, the continent `bounds` and the frame size `[W, H]`:
///
/// ```text
/// k     = W < H ? (float)(x1 − x0) / W : (float)(y1 − y0) / H
/// u     = 1 − t
/// cx    = focus.x·t + ((float)(x0 + x1)·0.5)·u
/// halfW = ((W·k)·u + W·t)·0.5
/// ```
///
/// and likewise in `y`. At `t = 1` one frame unit is one world-map unit; at
/// `t = 0` the bounds fit the frame's shorter axis. `W < H` is strict and
/// ordered: a square frame, or NaN, takes the `y` span. Bounds sums and differences are `u32`, wrapping.
#[must_use]
pub fn world_map_view_rect(t: f32, focus: WorldMapPos, bounds: Rect4u, frame: [f32; 2]) -> Rect4f {
    let [w, h] = frame;
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let (sum_x, sum_y) = (
        bounds.x0.wrapping_add(bounds.x1) as f32,
        bounds.y0.wrapping_add(bounds.y1) as f32,
    );
    #[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
    let k = if w < h {
        bounds.x1.wrapping_sub(bounds.x0) as f32 / w
    } else {
        bounds.y1.wrapping_sub(bounds.y0) as f32 / h
    };
    let u = 1.0 - t;
    let cx = focus.x * t + (sum_x * 0.5) * u;
    let half_w = f32::midpoint((w * k) * u, w * t);
    let cy = focus.y * t + (sum_y * 0.5) * u;
    let half_h = f32::midpoint(h * t, (h * k) * u);
    Rect4f {
        x0: cx - half_w,
        y0: cy - half_h,
        x1: cx + half_w,
        y1: half_h + cy,
    }
}

/// Whether a view rect is valid: `x1 >= x0` and `y1 >= y0`, ordered, so NaN is invalid.
fn view_is_valid(view: Rect4f) -> bool {
    view.x0 <= view.x1 && view.y0 <= view.y1
}

/// World map → frame: `f.x = ((w.x − x0) / (x1 − x0))·W`,
/// `f.y = H·(1 − (w.y − y0) / (y1 − y0))`. `view` is [`world_map_view_rect`]'s; `frame` is
/// `[W, H]`. `None` on an invalid view rect.
#[must_use]
pub fn world_map_to_frame(view: Rect4f, frame: [f32; 2], w: WorldMapPos) -> Option<[f32; 2]> {
    if !view_is_valid(view) {
        return None;
    }
    let nx = (w.x - view.x0) / (view.x1 - view.x0);
    let ny = (w.y - view.y0) / (view.y1 - view.y0);
    Some([nx * frame[0], frame[1] * (1.0 - ny)])
}

/// Frame → world map: `w.x = x0 + (f.x / W)·(x1 − x0)`, `w.y = y0 + (1 − f.y / H)·(y1 − y0)`.
/// `None` on an invalid view rect, as [`world_map_to_frame`].
#[must_use]
pub fn frame_to_world_map(view: Rect4f, frame: [f32; 2], f: [f32; 2]) -> Option<WorldMapPos> {
    if !view_is_valid(view) {
        return None;
    }
    Some(WorldMapPos {
        x: view.x0 + (f[0] / frame[0]) * (view.x1 - view.x0),
        y: view.y0 + (1.0 - f[1] / frame[1]) * (view.y1 - view.y0),
    })
}

#[cfg(test)]
mod tests;
