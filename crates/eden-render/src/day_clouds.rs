//! OURS, beyond the client: what the clouds of Day and Night's sky are drawn
//! from.
//!
//! `shaders/day_clouds.glsl` draws them. It is an include without a pass:
//! the sky's shader has a [`DayClouds`] in its uniforms and calls
//! `day_clouds`, whose clouds it lays over its own colour, with two linear,
//! repeating textures.
//!
//! Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT).

use vulkano::buffer::BufferContents;

/// The twin of `day_clouds.glsl`'s `DayClouds`, which says what each number
/// is.
#[derive(Clone, Copy, Debug, Default, PartialEq, BufferContents)]
#[repr(C)]
pub struct DayClouds {
    /// The offset of the pattern, its scale, the bend at the horizon.
    pub drift: [f32; 4],
    /// Turns and stretches the pattern: a 2x2 matrix by rows.
    pub frame: [f32; 4],
    /// Cumulus, cirrus, the opacity, the added brightness.
    pub families: [f32; 4],
    /// Stratus, altocumulus, lenticular, cumulonimbus.
    pub variants: [f32; 4],
    /// Cutoff, inverse width, thickness, altostratus.
    pub shape: [f32; 4],
    /// Cloud cover, the region's share (only the painted sky's shader reads
    /// it, [`Self::dusk`] and [`Self::rim`]), how directional the light is,
    /// the painted light.
    pub amounts: [f32; 4],
    /// The underside's colour, the brightness.
    pub base: [f32; 4],
    /// The region's dusk, the thin clouds' strength.
    pub dusk: [f32; 4],
    /// The region's night horizon, its glow.
    pub rim: [f32; 4],
    /// The light's colour; the fourth is not read.
    pub source: [f32; 4],
}

#[cfg(test)]
#[path = "day_clouds/tests.rs"]
mod tests;
