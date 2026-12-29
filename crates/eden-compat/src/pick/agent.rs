//! The agent leg of the pick: the agent finder's vertical
//! cylinders.
//!
//! | here | client |
//! |---|---|
//! | [`intersect_line_circle`] | the line-circle intersection |
//! | [`intersect_cylinder`] | the view agent's cylinder intersection |
//! | [`Bounds`] | the per-class intersect bounds: base, character and item overrides |
//! | [`find_agent`], [`self_distance`] | the agent finder |
//!
//! # `eden_math::intersect_line_circle` is NOT this routine
//!
//! It keeps its intermediates in `f64` and refuses a NaN discriminant; the
//! client rounds every operation to `f32` and takes a NaN discriminant as a
//! hit, so [`intersect_line_circle`] here is the client's copy and the
//! `eden-math` one is not.
//!
//! # What is and is not here
//!
//! [`find_agent`] is the selection loop — the terrain-clipped ray, the
//! `0.9 × |near → self|` floor, the `rank · 200` penalty, the later-agent tie
//! rule. The per-agent **model fallback** (the model cone test at radius
//! `0.01` over the posed render geosets) is
//! an input: `Candidate::model_hit` carries what the caller computed with
//! [`super::cone::model_cone_hit`] over the agent's CPU-posed parts. The
//! name-tag highlight passes are UI and not here.

#![allow(clippy::arithmetic_side_effects, clippy::float_cmp)]

use super::Vec3;
use crate::table_math::table_sqrt;

/// The agent finder's ray length before the terrain clip: `5000.0` (the walk
/// ray is 25000).
pub const AGENT_RAY_LENGTH: f32 = 5000.0;

/// The minimum pick distance with no self agent: `500.0`.
pub const NO_SELF_FLOOR: f32 = 500.0;

/// The self-distance floor's factor: `0.9`, applied to an `f32`.
pub const SELF_FLOOR_FACTOR: f32 = 0.9;

/// The rank penalty in world units: `200.0`.
pub const RANK_PENALTY: f32 = 200.0;

/// The model fallback's flat floor: `20.0`.
pub const MODEL_FLOOR: f32 = 20.0;

/// A living character's pick band starts this far up its height (`0.2`).
pub const CHAR_BAND_LOW: f32 = 0.2;

/// ...and ends this far up (`0.8`).
pub const CHAR_BAND_HIGH: f32 = 0.8;

/// An item's radius factor, `1.5`.
pub const ITEM_RADIUS_FACTOR: f32 = 1.5;

/// An item's minimum pick height, `25.0`.
pub const ITEM_MIN_HEIGHT: f32 = 25.0;

/// The line-circle intersection's `b` factor: `−2.0`.
pub const LINE_CIRCLE_B_FACTOR: f32 = -2.0;

/// The line-circle intersection's discriminant factor: `4.0`.
pub const LINE_CIRCLE_A_FACTOR: f32 = 4.0;

/// The client's line-circle intersection `(circle, p, d, &t0, &t1)`: the
/// line `p + t·d` against the circle; `Some((near, far))`. `None` when
/// `d` is zero or the discriminant is negative. **A NaN discriminant is a hit
/// with NaN roots**, as in the client.
#[must_use]
pub fn intersect_line_circle(
    centre: [f32; 2],
    radius: f32,
    p: [f32; 2],
    d: [f32; 2],
) -> Option<(f32, f32)> {
    let fx = p[0] - centre[0];
    let fy = p[1] - centre[1];
    let a = d[0] * d[0] + d[1] * d[1];
    if a == 0.0 {
        return None;
    }
    let b = (d[1] * fy + d[0] * fx) * LINE_CIRCLE_B_FACTOR;
    let cc = (fy * fy + fx * fx) - radius * radius;
    let disc = b * b - cc * (a * LINE_CIRCLE_A_FACTOR);
    if 0.0 > disc {
        return None;
    }
    let two_a = a + a;
    let mid = b / two_a;
    let half = disc.sqrt() / two_a;
    Some((mid - half, mid + half))
}

/// The view agent's cylinder intersection: the vertical
/// cylinder over `centre` with `z` from `z_lo` to `z_hi` (the **overlap** of
/// the two root heights with the slab, not containment). On a hit `*t`
/// becomes the nearer root (`tf` on a tie). The client lets NaN through every
/// compare.
pub fn intersect_cylinder(
    centre: [f32; 2],
    radius: f32,
    z_lo: f32,
    z_hi: f32,
    o: Vec3,
    d: Vec3,
    t: &mut f32,
) -> bool {
    let Some((tn, tf)) = intersect_line_circle(centre, radius, [o[0], o[1]], [d[0], d[1]]) else {
        return false;
    };
    if *t < tn && *t < tf {
        return false;
    }
    let zf = tf * d[2] + o[2];
    let zn = d[2] * tn + o[2];
    // Written as the rejections so an unordered compare passes, as the client's.
    if zn <= z_lo && zf <= z_lo {
        return false;
    }
    if z_hi <= zn && z_hi <= zf {
        return false;
    }
    // The client's compare is unordered: a NaN keeps `tf`.
    *t = if tf > tn { tn } else { tf };
    true
}

/// Which intersect-bounds an agent answers with. `z` is the agent's feet
/// (altitude `− 1.0`, one unit up); `radius` and `height` are its model's pick
/// cylinder times its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bounds {
    /// The base and gadget agents: `[z − h, z]`.
    Base,
    /// A living character: the band `[z − 0.8h, z − 0.2h]`.
    CharAlive,
    /// A dead character: `[z − 0.2h, z]`.
    CharDead,
    /// An item agent: radius `× 1.5`, height at least 25.
    Item,
}

/// An agent's cylinder as its intersect-bounds sets it up, or `false` when the
/// agent is not visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    /// World `(x, y)`.
    pub centre: [f32; 2],
    /// The feet, `−Z` up.
    pub z: f32,
    /// The radius.
    pub radius: f32,
    /// The height.
    pub height: f32,
    /// The class's override.
    pub bounds: Bounds,
    /// Whether the agent is visible.
    pub visible: bool,
}

impl Cylinder {
    /// The per-class intersect-bounds test.
    pub fn intersect(&self, o: Vec3, d: Vec3, t: &mut f32) -> bool {
        if !self.visible {
            return false;
        }
        let (radius, z_lo, z_hi) = match self.bounds {
            Bounds::Base => (self.radius, self.z - self.height, self.z),
            Bounds::CharAlive => (
                self.radius,
                self.z - CHAR_BAND_HIGH * self.height,
                self.z - CHAR_BAND_LOW * self.height,
            ),
            Bounds::CharDead => (self.radius, self.z - CHAR_BAND_LOW * self.height, self.z),
            Bounds::Item => {
                // `h < 25` compares against 25.0; a NaN height is kept, as in
                // the client.
                let h = if self.height < ITEM_MIN_HEIGHT {
                    ITEM_MIN_HEIGHT
                } else {
                    self.height
                };
                (self.radius * ITEM_RADIUS_FACTOR, self.z - h, self.z)
            }
        };
        intersect_cylinder(self.centre, radius, z_lo, z_hi, o, d, t)
    }
}

/// One agent as the agent finder's loop sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The pick-type rank: `None` when not selectable under the mask, else the rank —
    /// `0.0` or `1.0` in the client, never anything else.
    pub rank: Option<f32>,
    /// Its cylinder.
    pub cylinder: Cylinder,
    /// The model fallback's hit distance, if the caller found one against
    /// the `t` it was handed (the model intersect).
    pub model_hit: Option<f32>,
}

/// The agent finder's distance from the ray origin to the player's own
/// agent: each difference an `f32`, `(x² + y²) + z²`,
/// then the **table** square root. [`find_agent`]'s floor is `0.9×` this.
#[must_use]
pub fn self_distance(near: Vec3, own: Vec3) -> f32 {
    let ey = own[1] - near[1];
    let ex = own[0] - near[0];
    let ez = own[2] - near[2];
    table_sqrt((ex * ex + ey * ey) + ez * ez)
}

/// The agent finder's selection loop, after the ray and
/// its terrain clip: `t_max` is `AGENT_RAY_LENGTH` already clipped by
/// the terrain intersection, `self_dist` the table-square-root
/// distance from the ray origin to the player's own agent (`None`: no self).
///
/// A cylinder hit that clears the floor and is not farther than the best so
/// far **replaces** it — later agents win ties — and from then on no model
/// fallback is consulted for anyone. The fallback's result is used only when
/// no cylinder winner exists. Returns the index of the chosen candidate.
#[must_use]
pub fn find_agent(
    candidates: &[Candidate],
    near: Vec3,
    dir: Vec3,
    t_max: f32,
    self_dist: Option<f32>,
) -> Option<usize> {
    let min_dist = self_dist.map_or(NO_SELF_FLOOR, |d| d * SELF_FLOOR_FACTOR);
    let clamp = |e: f32| if e <= t_max || e.is_nan() { e } else { t_max };
    let (mut best, mut best_t) = (None, t_max);
    let (mut best_model, mut best_model_t) = (None, t_max);
    for (i, c) in candidates.iter().enumerate() {
        let Some(rank) = c.rank else {
            continue;
        };
        let mut hit = best_t;
        if c.cylinder.intersect(near, dir, &mut hit) {
            let e = clamp(rank * RANK_PENALTY + hit);
            if min_dist < e && e <= best_t {
                best = Some(i);
                best_t = e;
                continue;
            }
        }
        if best.is_some() {
            continue;
        }
        if let Some(mh) = c.model_hit {
            let e = clamp(rank * RANK_PENALTY + mh);
            if MODEL_FLOOR < e && e <= best_model_t {
                best_model = Some(i);
                best_model_t = e;
            }
        }
    }
    best.or(best_model)
}
