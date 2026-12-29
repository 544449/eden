//! Agent body-blocking arithmetic: the client-exact leaves the collision
//! events are built from.
//! Pure functions; the agent cell map, the events and their timers are
//! `eden-client`'s (`world`).
//!
//! | here | client |
//! |---|---|
//! | [`reach_sq`] | contact reach² |
//! | [`team_radius_min`] | the `min` it calls |
//! | [`time_to_contact`] | time to contact |
//! | [`path_around_candidate`] | the path-around arithmetic |
//! | [`cell_rect`] | a disk's 2048-unit cell rectangle |
//!
//! # Precision
//!
//! **Every operation rounds to `f32`**, as the client's does: plain `f32` in the
//! client's association, never `mul_add`. [`time_to_contact`]'s one square root is
//! a real one; [`path_around_candidate`]'s are the tables ([`table_sqrt`],
//! [`table_inv_sqrt`]). [`cell_rect`]'s floor and ceil are
//! [`f32_to_i32_floor`] and [`f32_to_i32_ceil`].
//!
//! # NaN
//!
//! Every compare's NaN branch is the client's, stated at each site. Where the
//! client asserts, Eden returns
//! [`CollisionAssert`].

// Client arithmetic kept as it is: the float compares are the client's own
// exact tests.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names
)]

use crate::table_math::{f32_to_i32_ceil, f32_to_i32_floor, table_inv_sqrt, table_sqrt};

/// The gap kept between two agents of one def. The caller passes it to
/// [`reach_sq`].
pub const AGENT_DEF_SPACING: f32 = 56.0;

/// One agent cell, world units: [`cell_rect`] scales by `2^-11`.
pub const AGENT_CELL: f32 = 2048.0;

/// [`path_around_candidate`]'s assert slack: `1.0`.
pub const SIDESTEP_ASSERT_SLACK: f32 = 1.0;

/// [`path_around_candidate`]'s clearance past the reach: `10.0`.
pub const SIDESTEP_CLEARANCE: f32 = 10.0;

/// A client assertion, refused instead of crashing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollisionAssert {
    /// `c >= 0` (ordered: NaN asserts).
    NegativeC {
        /// `|rel|² − reach²`.
        c: f32,
    },
    /// The target is valid.
    InvalidTarget,
    /// The target differs from the start.
    TargetIsFrom,
    /// `sqrt(reach²) + 1 >= dist_from_line` (ordered: NaN asserts).
    BeyondReach {
        /// The blocker's signed distance from the line `from → target`.
        dist_from_line: f32,
    },
}

/// One agent's fields [`reach_sq`] reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReachAgent {
    /// The agent id.
    pub id: u32,
    /// The agent def.
    pub def: u32,
    /// The agent it walks to (0: none).
    pub move_target: u32,
    /// The bounding radius.
    pub radius: f32,
    /// The team token (0: none).
    pub team: u32,
    /// The team radius.
    pub team_radius: f32,
}

/// The client's `min(&this, &other)`: `other` when it is `<=`
/// `this` **or either is NaN** (an unordered compare), else `this`.
#[must_use]
pub fn team_radius_min(this: f32, other: f32) -> f32 {
    if other > this { this } else { other }
}

/// Contact reach² of `this` against `other`:
/// different defs touch at the two radii; one def keeps `spacing`
/// ([`AGENT_DEF_SPACING`]) between them unless both carry one non-zero team
/// token and neither walks to the other, when they touch at twice the smaller
/// team radius ([`team_radius_min`], `this` first).
#[must_use]
pub fn reach_sq(this: &ReachAgent, other: &ReachAgent, spacing: f32) -> f32 {
    let reach = if this.def != other.def {
        other.radius + this.radius
    } else if this.team == 0
        || this.team != other.team
        || this.move_target == other.id
        || other.move_target == this.id
    {
        (other.radius + this.radius) + spacing
    } else {
        let m = team_radius_min(this.team_radius, other.team_radius);
        m + m
    };
    reach * reach
}

/// Time to contact, seconds: `d2 = |rel|²`,
/// `a = |relV|²`, `b = rel·relV`, `r2` = reach². `+∞` when the two never
/// meet: `a == 0` (exact; NaN goes on), a tangent or a miss
/// (`!(disc > 0)`; NaN goes on), or a root behind (`t < 0`; a NaN `t` is
/// returned).
///
/// # Errors
///
/// [`CollisionAssert::NegativeC`] for `!(d2 − r2 >= 0)`: already touching,
/// or NaN.
pub fn time_to_contact(d2: f32, a: f32, b: f32, r2: f32) -> Result<f32, CollisionAssert> {
    let c = d2 - r2;
    // Only an ordered equal to 0 returns.
    if a == 0.0 {
        return Ok(f32::INFINITY);
    }
    // `0 < c` or `0 == c` goes on; NaN asserts.
    if c.is_nan() || c < 0.0 {
        return Err(CollisionAssert::NegativeC { c });
    }
    let disc = b * b - a * c;
    // On when `0 < disc` or unordered.
    if disc <= 0.0 {
        return Ok(f32::INFINITY);
    }
    let t = (-b - disc.sqrt()) / a;
    // Infinity for `0 > t` only; NaN is returned.
    Ok(if t < 0.0 { f32::INFINITY } else { t })
}

/// The path-around candidate `(from, blocker, reach²)` before validation (up
/// to the walkability check): the mover at `from`,
/// bound for `target` with velocity `velocity`, sidesteps `blocker`. `None`
/// is the client's sentinel `(+∞, +∞)`: the target itself is within reach
/// of the blocker (`|target − blocker|² < reach²`, strict; NaN goes on).
///
/// The step is the velocity turned a quarter turn away from the blocker
/// (the side of the line `from → target` it is on; NaN takes the `>= 0`
/// side), of length `table_sqrt(reach²) + 10 − |perp|`. The caller validates
/// it (walkability, progress, the 4-point walk) and keeps the
/// plane.
///
/// # Errors
///
/// [`CollisionAssert::InvalidTarget`] (`target` is `(+∞, +∞)`),
/// [`CollisionAssert::TargetIsFrom`] (exact), and
/// [`CollisionAssert::BeyondReach`] when the blocker is farther than
/// `sqrt(reach²) + 1` from the line on the positive side, or NaN.
pub fn path_around_candidate(
    from: [f32; 2],
    target: [f32; 2],
    blocker: [f32; 2],
    reach2: f32,
    velocity: [f32; 2],
) -> Result<Option<[f32; 2]>, CollisionAssert> {
    // Invalid only for an ordered `+∞` on both axes.
    if target[0] == f32::INFINITY && target[1] == f32::INFINITY {
        return Err(CollisionAssert::InvalidTarget);
    }
    if from[0] == target[0] && from[1] == target[1] {
        return Err(CollisionAssert::TargetIsFrom);
    }
    let tdy = target[1] - blocker[1];
    let tdx = target[0] - blocker[0];
    let target_d2 = tdx * tdx + tdy * tdy;
    // On when `reach² <= d²` or NaN.
    if reach2 > target_d2 {
        return Ok(None);
    }
    let ex = from[0] - target[0];
    let ey = target[1] - from[1];
    let inv = table_inv_sqrt(ey * ey + ex * ex);
    // `(b, a)`: the unit right-hand normal of `from → target`.
    let a = inv * ex;
    let b = inv * ey;
    let from_dot = from[0] * b + from[1] * a;
    let blocker_dot = blocker[0] * b + blocker[1] * a;
    let dist_from_line = -from_dot + blocker_dot;
    let reach = table_sqrt(reach2);
    let limit = reach + SIDESTEP_ASSERT_SLACK;
    // `perp < s + 1` or equal goes on; NaN asserts.
    if dist_from_line.is_nan() || limit.is_nan() || dist_from_line > limit {
        return Err(CollisionAssert::BeyondReach { dist_from_line });
    }
    let k = (reach + SIDESTEP_CLEARANCE) - dist_from_line.abs();
    // `0 < perp`, equal or NaN keep
    // `(vx, −vy)`.
    let away = dist_from_line < 0.0;
    let ox = if away { -velocity[0] } else { velocity[0] };
    let oy = if away { velocity[1] } else { -velocity[1] };
    let iv = table_inv_sqrt(oy * oy + ox * ox);
    Ok(Some([from[0] + k * (iv * oy), from[1] + k * (iv * ox)]))
}

/// The cell rectangle of the disk at `p`, radius `r`:
/// `[x0, y0, x1, y1]` in [`AGENT_CELL`] cells, `x0 = ceil((x − r)/2048) − 1`,
/// `x1 = floor((x + r)/2048) + 1` (and `y` alike), each the low byte of the
/// 32-bit conversion, wrapping (one-byte arithmetic). A side strictly inside a
/// cell gets that cell; a side on a boundary gets the cell beyond. NaN and
/// out-of-range sides convert to `i32::MIN`, low byte 0, so `-1` / `1`.
#[must_use]
pub fn cell_rect(p: [f32; 2], r: f32) -> [i8; 4] {
    let scale = 1.0 / AGENT_CELL;
    let low = |c: f32| low_byte(f32_to_i32_ceil((c - r) * scale)).wrapping_sub(1);
    let high = |c: f32| low_byte(f32_to_i32_floor((c + r) * scale)).wrapping_add(1);
    [low(p[0]), low(p[1]), high(p[0]), high(p[1])]
}

/// The low byte of the client's `int`, as its `int8` field.
fn low_byte(v: i32) -> i8 {
    let [byte, ..] = v.to_le_bytes();
    i8::from_le_bytes([byte])
}

#[cfg(test)]
mod tests;
