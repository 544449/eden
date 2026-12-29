//! The pathing map on the compass (**OURS**, a GWToolbox mod: its minimap draws it, the client does not).
//!
//! Per frame, through the shared surface helper
//! ([`crate::maps::pathing_overlay::draw::draw`]): the trapezoids of the bins within
//! [`COMPASS_REACH`] of the origin, projected as the compass projects a dot
//! (`world_to_compass`, without its rim cull) and cut on the CPU at the
//! terrain disc's own 16-gon ([`DISC_SEGMENTS`] at [`COMPASS_RIM`]), so
//! nothing draws past the disc; the shadow dropped by [`SHADOW_DROP`].
//!
//! | GWToolbox (`upstream/dev`) | here |
//! |---|---|
//! | `MinimapPlugin.h :32` `shadow_translation = -100`, view units of a 5000-radius circle (`Minimap.cpp` `FillCircle(0, 0, 5000)`) | [`SHADOW_DROP`] = `100 / 5000` of the rim, downward (Assumed: the view's y is up) |
//!
//! Source: the shadow's drop from GWToolbox++ `MinimapPlugin.h`,
//! `Widgets/Minimap/Minimap.cpp`.

use crate::maps::transform::{COMPASS_INV_SPAN, COMPASS_REACH, COMPASS_RIM, CompassBasis, GamePos};

use crate::maps::pathing_overlay::PathingOverlay;
use crate::maps::pathing_overlay::draw::{ConvexClip, DrawStyle, PathingDraw, draw};

#[cfg(test)]
mod tests;

/// The terrain disc's segment count.
pub const DISC_SEGMENTS: u16 = 16;
/// The shadow's drop, canvas units: GWToolbox's 100 of a 5000 radius.
pub const SHADOW_DROP: f32 = COMPASS_RIM * (100.0 / 5000.0);

/// `EdenPref::PathingMapCompass` (OURS, off): the pathing map on the compass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathingMode {
    /// Not drawn.
    #[default]
    Off,
    /// Over the client's terrain disc.
    Over,
    /// Instead of it: the disc is drawn without its terrain.
    Replace,
}

impl PathingMode {
    /// The pref's value: 1 over, 2 instead, anything else off.
    #[must_use]
    pub const fn from_pref(value: u32) -> Self {
        match value {
            1 => Self::Over,
            2 => Self::Replace,
            _ => Self::Off,
        }
    }
}

/// The frame's pathing map around `origin`: normalised canvas positions
/// (`CompassCanvas` `u, v`; `(0.5, 0.5)` the origin, `v` up), cut at the disc,
/// coloured by `style`.
#[must_use]
pub fn on_compass(
    overlay: &PathingOverlay,
    origin: GamePos,
    basis: CompassBasis,
    style: DrawStyle<'_>,
) -> PathingDraw {
    let area = [
        origin.x - COMPASS_REACH,
        origin.y - COMPASS_REACH,
        origin.x + COMPASS_REACH,
        origin.y + COMPASS_REACH,
    ];
    let project = canvas_projection(origin, basis);
    draw(
        overlay,
        area,
        &project,
        &disc_clip(),
        [0.0, -SHADOW_DROP],
        style,
    )
}

/// Game `x, y` to normalised compass canvas units (`world_to_compass`
/// without its rim cull).
pub fn canvas_projection(origin: GamePos, basis: CompassBasis) -> impl Fn([f32; 2]) -> [f32; 2] {
    let (c, s) = (basis.x, basis.y);
    move |p: [f32; 2]| {
        let dx = (p[0] - origin.x) * COMPASS_INV_SPAN;
        let dy = (p[1] - origin.y) * COMPASS_INV_SPAN;
        [(s * dx - c * dy) + 0.5, (s * dy + c * dx) + 0.5]
    }
}

/// The terrain disc's 16-gon in normalised canvas units.
#[must_use]
pub fn disc_clip() -> ConvexClip {
    ConvexClip::polygon([0.5, 0.5], COMPASS_RIM, DISC_SEGMENTS)
}
