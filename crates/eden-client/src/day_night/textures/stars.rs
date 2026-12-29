//! The night dome: the Milky Way. The single stars are drawn by the shader.
//!
//! Source: GWToolbox++ `Windows/GwForever/SkyTextures.cpp`, `Stars` (MIT).

use super::{Image, lerp, pack, scramble, square, to_unit};

/// The noise lattice's step from one row to the next.
const ROW_STRIDE: u32 = 11317;

fn random(value: u32) -> f32 {
    to_unit(scramble(value))
}

/// Value noise, -0.5 to 0.5.
fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (a, b) = (x - i, y - j);
    let a = a * a * (3.0 - 2.0 * a);
    let b = b * b * (3.0 - 2.0 * b);
    let id = (i as i32 as u32).wrapping_add((j as i32 as u32).wrapping_mul(ROW_STRIDE));
    let at = |step: u32| random(id.wrapping_add(step));
    lerp(
        lerp(at(0), at(1), a),
        lerp(at(ROW_STRIDE), at(ROW_STRIDE + 1), a),
        b,
    ) - 0.5
}

/// [`noise`] in `octaves`, each turned and shrunk.
fn dust(mut x: f32, mut y: f32, octaves: u32) -> f32 {
    let (mut sum, mut gain) = (0.0, 1.0);
    for _ in 0..octaves {
        sum += gain * noise(x, y);
        (x, y) = (x * 1.711 + y * 1.235 + 12.1, y * 1.711 - x * 1.235 + 8.7);
        gain *= 0.665;
    }
    sum
}

/// The Milky Way's RGB towards `(x, y, z)`; `None` far from its plane.
fn galaxy(x: f32, y: f32, z: f32, grain: f32) -> Option<[u8; 3]> {
    let across = (z - 0.391 * x - 0.239 * y) * 0.912;
    if across.abs() > 0.68 {
        return None;
    }
    let bell = |value: f32| (-square(value)).exp();
    let along = (0.30 * x + 0.954 * y).atan2(0.954 * x - 0.30 * y);
    let core = bell(along * 1.53);
    let width = 0.072 + 0.057 * core;
    let broad = dust(along * 3.2 + 1.0, across * 4.4 + 83.0, 5);
    let middle = dust(along * 13.4 + 9.0, across * 21.0 + 22.0, 6);
    let fine = dust(along * 47.0 + 11.0, across * 74.0 + 5.0, 4);
    let warped = across + 0.041 * broad + 0.016 * middle + 0.003 * fine;
    let plume = bell(warped / (width * 1.42));
    let band = bell(warped / width);
    let center = (-square(along * 3.2) - square((across - 0.014) * 9.4)).exp();
    let dark = dust(
        along * 6.7 + middle * 0.5 + 6.0,
        across * 25.0 + broad * 2.7 + 65.0,
        7,
    );
    let lane = bell((warped + 0.007 + 0.041 * dark + 0.009 * fine) / (0.013 + 0.022 * core));
    let spur = bell((warped - 0.052 + 0.021 * middle - 0.039 * broad + 0.012 * fine) / 0.012);
    let holes = (0.17 + 0.47 * dark + 0.29 * broad + 0.23 * fine).clamp(0.0, 1.0);
    let veil = (1.0 - 0.92 * lane) * (1.0 - 0.55 * spur) * (1.0 - 0.94 * holes);
    let knots = (1.0 + 0.74 * broad + 0.93 * middle + 0.69 * fine + 0.53 * grain).max(0.03);
    let field = (0.132 + 0.18 * core) * band * knots * veil;
    let hot = center * 0.28 * veil * (1.0 + 0.48 * middle + 0.55 * fine + 0.33 * grain);
    let halo =
        0.114 * plume * (1.0 + 0.41 * broad + 0.73 * middle + 0.38 * fine) * (0.44 + 0.56 * veil);
    let tint = (0.29 + core * 0.39 + middle * 0.31 + 0.46 * broad).clamp(0.0, 1.0);
    let haze = bell((across + 0.018 * broad) / 0.24)
        * (0.018 + 0.013 * core)
        * (0.78 + 0.45 * broad).clamp(0.0, 1.0);
    Some([
        pack(field * (0.54 + 0.54 * tint) + hot * 1.08 + halo * (0.48 + 0.27 * tint) + haze * 0.38),
        pack(field * (0.86 + 0.04 * tint) + hot * 0.81 + halo * 0.70 + haze * 0.7),
        pack(field * (1.3 - 0.39 * tint) + hot * 0.51 + halo * 1.28 + haze * 1.45),
    ])
}

/// The Milky Way over the whole disc of the square `image`.
pub(super) fn bake(image: &mut Image) {
    let size = image.width;
    for (j, row) in image.rgba.chunks_exact_mut(4 * size).enumerate() {
        let v = 2.0 * (j as f32 + 0.5) / size as f32 - 1.0;
        for (i, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let u = 2.0 * (i as f32 + 0.5) / size as f32 - 1.0;
            let radius = u * u + v * v;
            if radius > 1.003 {
                continue;
            }
            let z = 1.0 - radius;
            let scale = (1.0 + z).sqrt();
            let grain = random((j * size + i) as u32) - 0.5;
            if let Some(rgb) = galaxy(u * scale, v * scale, z, grain) {
                out[..3].copy_from_slice(&rgb);
            }
        }
    }
}
