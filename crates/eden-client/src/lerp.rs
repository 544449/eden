//! Linear interpolation, `a + (b − a)·t` (`t·(b − a) + a` is the same two
//! roundings). Helpers that round or truncate differently stay where they are,
//! named for what they do (e.g.
//! `eden_assets::material::light_anim::lerp_colour` truncates as the client
//! does; the UI's byte mixes round).

/// `a + (b − a)·t`: two roundings (no fused multiply-add).
#[must_use]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// [`lerp`] per axis.
#[must_use]
pub fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}
