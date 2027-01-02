//! The compass's quest locator: the active quest's marker inside the disc, an
//! arrow on the rim pointing at it when it is outside.
//!
//! | Here | What it is |
//! |---|---|
//! | [`LOCATOR_TEXTURE`], [`LOCATOR_OP`] | File 111829, op 7 (alpha) |
//! | [`QuestLocator::at`] | Shown while the quest point is not `(+INF, +INF)` |
//! | [`step_phase`] | `phase −= dt · 2π / 16`, wrapped into `[0, 2π)` |
//!
//! A newly set point's stars and sound are [`super::quest_effect`]'s.

use crate::maps::transform::{
    COMPASS_INV_SPAN, COMPASS_RIM_SQ, CompassBasis, CompassCanvas, GamePos,
};

/// The locator sheet: the marker on its left half, the arrow on its right.
pub const LOCATOR_TEXTURE: u32 = 111_829;
/// Its material op (alpha).
pub const LOCATOR_OP: u32 = 7;
/// The rim the arrow sits on, canvas units from the centre (`0.40625`; its
/// square is [`COMPASS_RIM_SQ`], past which the marker becomes the arrow).
pub const RIM: f32 = 0.406_25;
/// Inside this distance the marker fades towards the centre (`0.1015625`).
pub const FADE: f32 = 0.101_562_5;
/// One turn of the phase takes 16 s.
pub const PHASE_PERIOD_S: f32 = 16.0;

/// One frame's locator: where, how big, how turned and how opaque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuestLocator {
    /// The centre, canvas units.
    pub pos: CompassCanvas,
    /// The half-size, canvas units (`k · 16 / 256 / 2`).
    pub half: f32,
    /// The turn, radians.
    pub angle: f32,
    /// The arrow (the sheet's right half) rather than the marker.
    pub arrow: bool,
    /// The colour's alpha (white).
    pub alpha: u8,
}

/// The phase after `dt` seconds.
#[must_use]
pub fn step_phase(phase: f32, dt: f32) -> f32 {
    let p = phase - dt / PHASE_PERIOD_S * std::f32::consts::TAU;
    if p < 0.0 {
        p + std::f32::consts::TAU
    } else {
        p
    }
}

impl QuestLocator {
    /// The locator for the quest `point` seen from `origin` with `basis`, at
    /// `phase`.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the client's unsigned floor of 0..255"
    )]
    pub fn at(point: GamePos, origin: GamePos, basis: CompassBasis, phase: f32) -> Self {
        let mut dx = (point.x - origin.x) * COMPASS_INV_SPAN;
        let mut dy = (point.y - origin.y) * COMPASS_INV_SPAN;
        let (c, s) = (basis.x, basis.y);
        let mut angle = (c * dx + s * dy).atan2(s * dx - dy * c);
        let r2 = dx * dx + dy * dy;
        let r = r2.sqrt();
        let (arrow, alpha, k) = if r2 > COMPASS_RIM_SQ {
            dx = dx * RIM / r;
            dy = dy * RIM / r;
            (true, 0xff, (phase * 12.0).sin() * 0.1 + 1.5)
        } else {
            let alpha = if r < FADE {
                (r * 255.0 / FADE).floor().clamp(0.0, 255.0) as u8
            } else {
                0xff
            };
            angle += phase;
            (false, alpha, (phase * 8.0).sin() * 0.2 + 1.0)
        };
        Self {
            pos: CompassCanvas {
                u: (s * dx - dy * c) + 0.5,
                v: (c * dx + s * dy) + 0.5,
            },
            half: k * 16.0 / 256.0 / 2.0,
            angle,
            arrow,
            alpha,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORTH_UP: CompassBasis = CompassBasis { x: 0.0, y: 1.0 };

    /// **Fails if** a far point is not clamped to the rim as the arrow, a near
    /// one is not the fading marker, or the phase runs the wrong way.
    #[test]
    fn the_locator_is_an_arrow_outside_and_a_fading_marker_inside() {
        let origin = GamePos { x: 0.0, y: 0.0 };
        let far = QuestLocator::at(
            GamePos {
                x: 20_000.0,
                y: 0.0,
            },
            origin,
            NORTH_UP,
            0.0,
        );
        assert!(far.arrow);
        assert_eq!(far.alpha, 0xff);
        let d = ((far.pos.u - 0.5).powi(2) + (far.pos.v - 0.5).powi(2)).sqrt();
        assert!((d - RIM).abs() < 1e-4, "on the rim: {d}");
        // North-up: game +x is canvas +u.
        assert!(far.pos.u > 0.5 && (far.pos.v - 0.5).abs() < 1e-4);
        let near = QuestLocator::at(GamePos { x: 500.0, y: 0.0 }, origin, NORTH_UP, 0.0);
        assert!(!near.arrow);
        assert!(near.alpha < 0xff, "fades near the centre");
        let mid = QuestLocator::at(GamePos { x: 3000.0, y: 0.0 }, origin, NORTH_UP, 0.0);
        assert_eq!(mid.alpha, 0xff);
        let p = step_phase(0.0, 1.0);
        assert!(
            p > 5.0 && p < std::f32::consts::TAU,
            "wraps below zero: {p}"
        );
    }
}
