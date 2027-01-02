//! The compass's quest effect: two orange stars that turn against each other
//! on the quest locator for a second when a quest's point is set.
//!
//! | Here | What it is |
//! |---|---|
//! | [`EFFECT_TEXTURE`], [`EFFECT_OP`] | File 111831, op 4 (additive by alpha) |
//! | [`EFFECT_SOUND`] | Played as the effect starts |
//! | [`QuestEffect::advance`] | Its clock and its size, a damped spring towards 1 for the first half, towards nothing for the second |
//! | [`QuestEffect::stars`] | The two stars' sizes and turns |
//!
//! Every set point starts it again from nothing, the same point too. Its size
//! is in interface units: it does not follow the compass's size.

/// The star's texture.
pub const EFFECT_TEXTURE: u32 = 111_831;
/// Its material op (additive by alpha).
pub const EFFECT_OP: u32 = 4;
/// The sound a newly set point plays.
pub const EFFECT_SOUND: u32 = 122_702;
/// The stars' colour, RGB.
pub const EFFECT_RGB: [u8; 3] = [0xff, 0x80, 0x19];

/// How long it lasts, seconds.
const LENGTH_S: f32 = 1.0;
/// The first star's half-size at full scale, interface units.
const HALF: f32 = 65.0;
/// The second star's size over the first's.
const SECOND: f32 = 1.65;
/// The size it starts from and shrinks to.
const NOTHING: f32 = 0.0001;
/// The spring's smoothing time, seconds.
const SMOOTH_S: f32 = 0.5;
/// The fade in and the fade out, seconds each.
const FADE_S: f32 = 0.1;
/// The highest opacity.
const OPACITY: f32 = 0.85;

/// One star: its half-size (interface units) and its turn (radians,
/// clockwise).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Star {
    /// Half its side.
    pub half: f32,
    /// Its turn.
    pub angle: f32,
}

/// A running effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuestEffect {
    time: f32,
    scale: f32,
    velocity: f32,
}

impl Default for QuestEffect {
    fn default() -> Self {
        Self {
            time: 0.0,
            scale: NOTHING,
            velocity: 0.0,
        }
    }
}

impl QuestEffect {
    /// The effect `dt` seconds on; `None` once it is over.
    #[must_use]
    pub fn advance(self, dt: f32) -> Option<Self> {
        let time = self.time + dt;
        if time > LENGTH_S {
            return None;
        }
        let target = if time < LENGTH_S * 0.5 { 1.0 } else { NOTHING };
        let omega = 2.0 / SMOOTH_S;
        let x = dt * omega;
        let decay = 1.0 / (1.0 + x * (1.0 + x * (0.5 + x / 6.0)));
        let away = self.scale - target;
        let step = dt * (away * omega + self.velocity);
        Some(Self {
            time,
            scale: (away + step) * decay + target,
            velocity: (self.velocity - omega * step) * decay,
        })
    }

    /// The two stars, in draw order.
    #[must_use]
    pub fn stars(&self) -> [Star; 2] {
        let half = self.scale * HALF;
        let turn = self.time * std::f32::consts::PI * 1.5;
        [
            Star {
                half,
                angle: -turn * 3.0 / 5.0,
            },
            Star {
                half: half * SECOND,
                angle: turn,
            },
        ]
    }

    /// Their opacity: up over the first tenth, down over the last.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    pub fn alpha(&self) -> u8 {
        let fade = (self.time / FADE_S).min((LENGTH_S - self.time) / FADE_S);
        (fade.clamp(0.0, 1.0) * OPACITY * 255.0).floor() as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Fails if** the effect does not grow for half a second and shrink for
    /// the other, ends early or late, or both stars turn the same way.
    #[test]
    fn the_stars_grow_then_shrink_and_end_after_a_second() {
        const DT: f32 = 1.0 / 64.0;
        let mut effect = QuestEffect::default();
        assert_eq!(effect.alpha(), 0, "from nothing");
        let mut sizes = Vec::new();
        while let Some(next) = effect.advance(DT) {
            effect = next;
            sizes.push(effect.stars()[0].half);
            assert!(sizes.len() <= 64, "over after a second");
            if sizes.len() == 32 {
                assert_eq!(effect.alpha(), 216, "0.85 of 255");
                let [a, b] = effect.stars();
                assert!(a.angle < 0.0 && b.angle > 0.0);
                assert!((b.half / a.half - SECOND).abs() < 1e-4);
            }
        }
        assert_eq!(sizes.len(), 64);
        let peak = sizes.iter().copied().fold(0.0, f32::max);
        let at = sizes.iter().position(|&s| s >= peak).unwrap_or(0);
        assert!((28..42).contains(&at), "largest near the middle: {at}");
        assert!(peak > HALF * 0.4 && peak < HALF, "{peak}");
        assert!(sizes.last().is_some_and(|&s| s < peak * 0.7));
        assert_eq!(effect.alpha(), 0, "faded out");
    }

    /// **Fails if** a long frame makes the spring overshoot or blow up.
    #[test]
    fn a_long_frame_stays_in_range() {
        assert_eq!(QuestEffect::default().advance(5.0), None);
        let e = QuestEffect::default().advance(0.9).expect("running");
        assert!(e.stars()[0].half >= 0.0 && e.stars()[0].half <= HALF);
    }
}
