//! A character's cinematic fade (statement 37): the character view's fade, rate
//! and target.
//!
//! | Here | Client |
//! |---|---|
//! | [`CharFade::set_target`] | Starts a fade to `target` over `ms`: with `ms == 0` the fade becomes the target and the rate is 0; otherwise `rate = (target − fade) / (ms / 1000)`. The opacity becomes `fade · 255`, overridden while it is not 255 |
//! | [`CharFade::advance`] | Each step `dt`: while the target differs from the fade, `fade += dt · rate`, clamped at the target when it passes it in the rate's direction; the opacity follows |
//! | [`CharFade::opacity`] | The agent view's opacity byte |
//! | [`CharFade::overrides`] | The cinematic opacity override: on while the opacity is not 255 |
//!
//! Assumed: a character starts opaque, and the override flag lets the
//! cinematic's byte win over the viewpoint fade.

/// The opaque byte.
pub const OPAQUE: u8 = 255;
/// `ms / 1000.0`.
const MS_PER_SECOND: f32 = 1000.0;

/// One character's fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharFade {
    fade: f32,
    rate: f32,
    target: f32,
}

impl Default for CharFade {
    fn default() -> Self {
        Self {
            fade: 1.0,
            rate: 0.0,
            target: 1.0,
        }
    }
}

impl CharFade {
    /// Sets the fade target `(target, ms)`.
    pub fn set_target(&mut self, target: f32, ms: u32) {
        if ms == 0 {
            self.fade = target;
            self.rate = 0.0;
        } else {
            #[allow(clippy::cast_precision_loss, reason = "a ms field")]
            let seconds = ms as f32 / MS_PER_SECOND;
            self.rate = (target - self.fade) / seconds;
        }
        self.target = target;
    }

    /// `Advance(dt)`'s fade step.
    pub fn advance(&mut self, dt: f32) {
        #[allow(clippy::float_cmp, reason = "the client's own test")]
        if self.target == self.fade {
            return;
        }
        self.fade += dt * self.rate;
        let passed = (self.rate < 0.0 && self.fade < self.target)
            || (self.rate > 0.0 && self.fade > self.target);
        if passed {
            self.fade = self.target;
        }
    }

    /// `fade · 255`, truncated and saturated to an unsigned 32-bit value.
    fn raw(&self) -> u32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the client truncates and saturates to u32 (Rust's `as` saturates the same way)"
        )]
        let v = (self.fade * f32::from(OPAQUE)) as u32;
        v
    }

    /// The opacity byte: the raw value stored as a byte (its low 8 bits).
    #[must_use]
    pub fn opacity(&self) -> u8 {
        self.raw().to_le_bytes()[0]
    }

    /// The cinematic override: the raw value is not 255.
    #[must_use]
    pub fn overrides(&self) -> bool {
        self.raw() != u32::from(OPAQUE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fade to 0.2 over 400 ms moves
    /// at `−2/s` and stops at the target; `ms = 0` is at once. The override
    /// holds while the byte is below 255. Fails when the rate is `(target −
    /// fade) · ms`.
    #[test]
    fn a_character_fades_at_its_rate_and_stops_on_its_target() {
        let mut f = CharFade::default();
        assert!(!f.overrides());
        f.set_target(0.2, 400);
        f.advance(0.1);
        assert!((f.fade - 0.8).abs() < 1e-5);
        assert_eq!(f.opacity(), 204);
        assert!(f.overrides());
        f.advance(1.0);
        assert!((f.fade - 0.2).abs() < 1e-6, "clamped at the target");
        f.set_target(1.0, 0);
        assert_eq!(f.opacity(), OPAQUE);
        assert!(!f.overrides());
    }
}
