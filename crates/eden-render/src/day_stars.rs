//! OURS, beyond the client: what the night of Day and Night's sky is drawn
//! from: the stars and the Milky Way, the moon's face and glow, the northern
//! lights.
//!
//! `shaders/day_stars.glsl` draws them. It is an include without a pass: the
//! sky's shader has a [`DayStars`] in its uniforms and calls `day_moon_glow`,
//! `day_moon_face`, `day_stars` and `day_aurora`, then the clouds.
//!
//! Source: GWToolbox++ `Windows/GwForever/Shaders/sky.hlsli` (MIT).

use vulkano::buffer::BufferContents;

/// The twin of `day_stars.glsl`'s `DayStars`.
#[derive(Clone, Copy, Debug, Default, PartialEq, BufferContents)]
#[repr(C)]
pub struct DayStars {
    /// The stars' strength, the Milky Way's, the cosine and sine of its turn.
    pub stars: [f32; 4],
    /// Cloud cover, the region's share, the region's strength of the stars,
    /// how far the whole sky has turned round the zenith, radians.
    pub sky: [f32; 4],
    /// The moon's glow; 0 for the sun, up to 1 the more it is the moon.
    pub moon: [f32; 4],
    /// The northern lights' strength, their shape tonight, the hour's
    /// fraction.
    pub aurora: [f32; 4],
}

#[cfg(test)]
#[path = "day_stars/tests.rs"]
mod tests;
