//! Slider positions and the values they stand for.

use super::super::widgets::slider::Slider;

/// A slider position for `v` in `min..=max`.
pub(in crate::game) fn slider_at(v: u32, min: u32, max: u32) -> f32 {
    if max <= min {
        return 0.0;
    }
    let span = max.saturating_sub(min);
    let at = v.clamp(min, max).saturating_sub(min);
    #[allow(clippy::cast_precision_loss, reason = "pref ranges are small")]
    let t = at as f32 / span as f32;
    t
}

/// The value at slider position `t` in `min..=max`, rounded.
pub(in crate::game) fn slider_value(t: f32, min: u32, max: u32) -> u32 {
    let span = max.saturating_sub(min);
    #[allow(clippy::cast_precision_loss, reason = "pref ranges are small")]
    let at = (t.clamp(0.0, 1.0) * span as f32).round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=span"
    )]
    let at = at as u32;
    min.saturating_add(at.min(span))
}

/// The Graphics quality slider's range, 0..=3.
pub(super) const QUALITY_STEPS: u32 = 3;
/// The Graphics gamma slider's range, 0..=1000 ([`gamma_value`]).
pub(super) const GAMMA_STEPS: u32 = 1000;

/// A slider at 0 whose arrow keys move one of `steps` (`1 / (max − min)`).
pub(super) fn stepped(steps: u32) -> Slider {
    let mut s = Slider::new(0.0);
    s.set_steps(steps);
    s
}

/// The gamma slider's 0..=1000 → `FullscreenGamma`: `((v / 1000) · 3 + 0.5) ·
/// 65536`, truncated as the client's float-to-unsigned conversion does.
pub(super) fn gamma_value(t: f32) -> u32 {
    let g = (t.clamp(0.0, 1.0) * 3.0 + 0.5) * 65536.0;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0.5..=3.5 × 65536"
    )]
    let g = g as u32;
    g
}

/// The slider position a stored gamma shows; 0 (never set) is the left end.
pub(super) fn gamma_at(v: u32) -> f32 {
    if v == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, reason = "≤ 0x38000")]
    let g = v as f32 / 65536.0;
    ((g - 0.5) / 3.0).clamp(0.0, 1.0)
}
