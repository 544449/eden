//! OURS, beyond the client: what Day and Night's water is drawn from: more
//! ripples, the glitter of the sun and the moon, the sky in it, foam and the
//! rings around walking feet.
//!
//! `shaders/day_water.glsl` draws it, in the water's second shader
//! (`crate::water`'s `day`). The client's own water does not know of it.
//!
//! Source: GWToolbox++ `Windows/GwForever/Shaders/water_ps.hlsl` (MIT).

use vulkano::buffer::BufferContents;

/// The twin of `day_water.glsl`'s `DayWater`.
#[derive(Clone, Copy, Debug, Default, PartialEq, BufferContents)]
#[repr(C)]
pub struct DayWater {
    /// How far the second layer of ripples has moved, and the third.
    pub drift: [f32; 4],
    /// Strength, height of the ripples, glitter, tint.
    pub control: [f32; 4],
    /// Toward the light, Z up; how much the ripples turn its reflection.
    pub light: [f32; 4],
    /// The glitter's colour; the glow of warm water at night.
    pub glint: [f32; 4],
    /// The light on the ripples' backs, and where on them it lies.
    pub incident: [f32; 4],
    /// The sky's colour; how much of it is in the water.
    pub sky: [f32; 4],
    /// The clouds' colour; the fourth is not read.
    pub cloud_colour: [f32; 4],
    /// The offset of the clouds' pattern, its scale, the bend at the horizon.
    pub cloud_drift: [f32; 4],
    /// Turns and stretches the pattern: a 2x2 matrix by rows.
    pub cloud_frame: [f32; 4],
    /// Where a cloud begins, 1 / the range to a full one, the opacity. The
    /// fourth is the water pass's: how much foam is drawn along the shore.
    pub cloud_shape: [f32; 4],
    /// The last two steps: where, in the game's space, and their age, 0 new
    /// and 1 gone.
    pub steps: [[f32; 4]; 2],
}

#[cfg(test)]
#[path = "day_water/tests.rs"]
mod tests;
