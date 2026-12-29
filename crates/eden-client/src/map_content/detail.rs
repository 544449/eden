//! The client's "maximum detail" preference (Graphics Options "Enhanced Draw
//! Distance"): one switch that acts on several systems at once. On:
//!
//! - the haze multiplier is 1.55 (off: `1.0`) -> [`haze_multiplier`];
//! - the zones' fade multiplier is 2 (off: `1`) -> [`zone_detail`];
//! - the props' distance multiplier is 2 (off: `1`) ->
//!   [`props_distance_multiplier_for`], the props' view cap;
//! - the terrain update and LOD distance multipliers (`2` / `10.0`; off `1` / `1.0`);
//! - the model LOD and impostor kill switches, held (off: released). While the
//!   LOD one is held, every model picks LOD 0, so neither a reduced geoset nor
//!   reduced cloth is drawn.
//!
//! On a PC the first-run value is **on** and a stored value wins.
//!
//! Eden reads it where it builds: the sky's haze and the scattered plants' radii
//! at map load (the client latches the zones' multiplier at map load; its haze
//! moves at once), and the props' view cap each frame, and an agent's model
//! LOD each frame ([`model_lod_for`]). The terrain multipliers are not wired:
//! Eden has no terrain LOD.

use std::sync::atomic::{AtomicBool, Ordering};

/// The haze multiplier under maximum detail.
pub const MAX_DETAIL_HAZE_MULTIPLIER: f32 = 1.55;

/// The zones' fade multiplier under maximum detail.
pub const MAX_ZONE_DETAIL: u32 = 2;

/// The preference's value this run; the client's PC default.
static MAX_DETAIL: AtomicBool = AtomicBool::new(true);

/// Sets the preference (the Options apply).
pub fn set_max_detail(on: bool) {
    MAX_DETAIL.store(on, Ordering::Relaxed);
}

/// Whether maximum detail is on.
#[must_use]
pub fn max_detail() -> bool {
    MAX_DETAIL.load(Ordering::Relaxed)
}

/// The haze multiplier for `on`: [`MAX_DETAIL_HAZE_MULTIPLIER`], else `1.0`.
#[must_use]
pub const fn haze_multiplier_for(on: bool) -> f32 {
    if on { MAX_DETAIL_HAZE_MULTIPLIER } else { 1.0 }
}

/// The haze multiplier this run.
#[must_use]
pub fn haze_multiplier() -> f32 {
    haze_multiplier_for(max_detail())
}

/// The props' distance multiplier for `on`: 2, else 1 (the props' view cap,
/// `crate::map_content::vis::prop_view_cap`).
#[must_use]
pub const fn props_distance_multiplier_for(on: bool) -> u8 {
    if on { 2 } else { 1 }
}

/// The model LOD (`0..=2`) a model picks for an instance `distance_sq` from the
/// camera, its bounding cylinder 0 of `radius` and `height` (top − bottom): `s
/// = d² · (72 / max(2r, h))`, LOD 0 under 250000, LOD 1 under 1.5625e6, else
/// LOD 2. Under maximum detail (the model LOD kill switch held) always 0.
#[must_use]
pub fn model_lod_for(on: bool, distance_sq: f32, (radius, height): (f32, f32)) -> u8 {
    if on {
        return 0;
    }
    let s = distance_sq * (72.0 / (2.0 * radius).max(height));
    if s < 250_000.0 {
        0
    } else if s < 1_562_500.0 {
        1
    } else {
        2
    }
}

/// The zones' fade multiplier for `on`: [`MAX_ZONE_DETAIL`], else `1`.
#[must_use]
pub const fn zone_detail_for(on: bool) -> u32 {
    if on { MAX_ZONE_DETAIL } else { 1 }
}

/// The zones' fade multiplier this run.
#[must_use]
pub fn zone_detail() -> u32 {
    zone_detail_for(max_detail())
}

#[cfg(test)]
mod tests {
    use super::model_lod_for;

    #[test]
    fn model_lod_follows_the_distance_rule_only_off() {
        // The default cylinder (36, 72): k = 72 / 72 = 1, so s = d².
        let cylinder = (36.0, 72.0);
        assert_eq!(model_lod_for(true, 1.0e9, cylinder), 0);
        assert_eq!(model_lod_for(false, 499.0 * 499.0, cylinder), 0);
        assert_eq!(model_lod_for(false, 500.0 * 500.0, cylinder), 1);
        assert_eq!(model_lod_for(false, 1249.0 * 1249.0, cylinder), 1);
        assert_eq!(model_lod_for(false, 1250.0 * 1250.0, cylinder), 2);
        // A tall model (h = 288 > 2r) keeps LOD 0 twice as far.
        assert_eq!(model_lod_for(false, 999.0 * 999.0, (36.0, 288.0)), 0);
    }
}
