//! Day and Night: the hour, the sky and the light of a map that has a day.
//! The client has none of it; off by default.
//!
//! | here | what |
//! |---|---|
//! | [`settings`] | what the player can set, with the defaults |
//! | [`rows`] | the same as rows of the options |
//! | [`climate`] | which maps have a day; their climate and colours |
//! | [`clock`] | the hour, and how far the clouds have moved |
//! | [`cloud_terms`] | what the sky's clouds are drawn from |
//! | [`light`] | what the hour makes of the map's light and haze |
//! | [`lights`] | which flames and glows give light, and the point lights they make |
//! | [`shadow_terms`] | how dark the day's shadows are and how far they go |
//! | [`star_terms`] | what the stars, the moon and the northern lights are drawn from |
//! | [`state`] | the state of the day: [`state::evaluate`], once a frame |
//! | [`sky`] | the colours of the sky, and of the fog that ends in it |
//! | [`air`] | the haze in the distance, and the rays of the sun or the moon |
//! | [`finish`] | how the finished picture is sharpened and graded |
//! | [`textures`] | the sky's textures |
//! | [`water`] | what the day makes of the water |
//!
//! All of it is plain arithmetic: the time comes from the caller, and the
//! clouds in front of the sun through a closure ([`state::CloudMass`]) over
//! the baked cloud texture.
//!
//! Source: GWToolbox++ `Windows/GwForever/` (MIT).

pub mod air;
pub mod climate;
pub mod clock;
pub mod cloud_terms;
pub mod finish;
pub mod light;
pub mod lights;
pub mod rows;
pub mod settings;
pub mod shadow_terms;
pub mod sky;
pub mod star_terms;
pub mod state;
pub mod textures;
pub mod water;

/// 0 at `low`, 1 at `high`, smooth between and flat outside.
fn smoothstep(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
