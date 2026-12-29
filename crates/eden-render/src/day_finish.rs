//! OURS, beyond the client: Day and Night's finish of the picture,
//! sharpening, the hour's painted light and its haze, the light and the glow
//! of flames, the hour's rays, and grading, after the world and before the UI.
//!
//! It is drawn in the place of the render scale's downsample
//! ([`crate::render_scale`]), by a second pipeline whose shader includes the
//! downsample and the client's tint, so all three are one draw. The world
//! then draws into its own image, FXAA runs at the world's extent before it,
//! and the UI is drawn over the finished frame. Without a [`DayFinish`]
//! there is no such image and no pipeline.
//!
//! The camera prepass tells the sky, which is neither sharpened nor painted.
//! It is drawn for the finish when nothing else wants it, but only while
//! there is light to paint or the glow is on; without it nothing is painted.
//!
//! Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl` (MIT).

pub(crate) mod air;

pub use air::DAY_AIR_CONSTANTS;

/// What the finish does this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayFinish {
    /// How much is sharpened, `0..=1`; 0: nothing.
    pub sharpen: f32,
    /// The exposure, and how much contrast, vibrance and warmth are added;
    /// `None`: no grading.
    pub grade: Option<[f32; 4]>,
    /// The hour's light, `None`: none is painted. First what it leaves of a
    /// grey surface's light (red, green, blue) and the share of its colour a
    /// surface keeps; then the day, the low sun, the night, and how strongly
    /// they paint; then how much brighter than that light white is that faces
    /// the moon (1 by day), and the share of its colour a surface would keep
    /// by day under the same clouds.
    pub paint: Option<[[f32; 4]; 3]>,
    /// The haze and the rays, drawn only with `paint`; `None`: neither.
    /// Toward the light (Z up) and how much of it is up; the low sun, the
    /// night, the clouds and the haze; the mist by day and how thick it is;
    /// at night, and how thick the distance is; the moonlight, the moon's
    /// own, the sun's glow and the rays.
    pub air: Option<[[f32; 4]; DAY_AIR_CONSTANTS]>,
    /// How strongly flames and spells glow, `0..=1` ([`crate::glow`]); 0:
    /// they do not, and nothing is held for it.
    pub glow: f32,
    /// How bright the light is that they throw on the surfaces around them, as
    /// far as no point light gives it ([`crate::glow::light`]), drawn only
    /// with `paint`; 0: none, and nothing is held for it.
    pub light: f32,
}

impl DayFinish {
    /// The strengths of the glow and of its light, 0 where they are not drawn.
    pub(crate) fn glows(finish: Option<&Self>) -> [f32; 2] {
        finish.map_or([0.0; 2], |finish| {
            let light = finish.paint.map_or(0.0, |_| finish.light);
            [finish.glow, light]
        })
    }
}

#[cfg(test)]
#[path = "day_finish/tests.rs"]
mod tests;
